//! Session registry + PTY commands.
//!
//! Backend owns every Session, keyed by a stable id, independent of the Tab UI
//! (ADR-0004). Output streams as coalesced raw bytes (ADR-0002/0003) over a per-Session
//! Tauri Channel, with ack-based flow control; input arrives via `write_pty`. When the
//! shell exits, one final EMPTY message tells the frontend (see the flusher).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use tauri::ipc::{Channel, Response};
use tauri::State;

use crate::cwd::Osc7Scanner;

pub type SessionId = u32;

/// Coalescing caps (ADR-0003): flush a batch when it reaches SIZE_CAP bytes or when
/// TIME_CAP has elapsed since the first byte of the batch, whichever comes first.
const SIZE_CAP: usize = 64 * 1024;
const TIME_CAP: Duration = Duration::from_millis(6);
const READ_BUF: usize = 8192;

/// Flow control. `channel.send` is fire-and-forget into an unbounded queue, and xterm.js
/// parses far slower than a PTY can emit — so without a brake, `cat`ting a big file queues
/// the whole thing in memory (and xterm silently *discards* output past its own 50MB
/// watermark). The frontend acks each batch once xterm has parsed it (`ack_pty`); the flusher
/// stops sending past IN_FLIGHT_CAP unacked bytes, the reader stops draining the PTY past
/// PENDING_CAP buffered bytes, and the kernel then throttles the producer at the tty — which
/// is how a normal terminal behaves. Memory per session is bounded by the sum of the two.
const IN_FLIGHT_CAP: usize = 1024 * 1024;
const PENDING_CAP: usize = 1024 * 1024;
/// Re-check interval while parked on a cap, so a park can't be lost if a wakeup races the
/// wait. A webview that stops acking entirely *does* park its session indefinitely — that's
/// the intended behaviour, and the alternative is the unbounded buffering this exists to kill.
const BACKPRESSURE_TICK: Duration = Duration::from_millis(100);

struct Session {
    /// Input goes to a dedicated writer thread rather than being written inline by the command.
    /// A write to the PTY master blocks once the slave's input queue fills (~1KB on macOS) and
    /// the foreground process isn't reading stdin — a paste into a running build. Writing from
    /// the command would park whichever thread it runs on; doing it from N concurrent async
    /// tasks would also let keystrokes race and reach the shell out of order. A queue keeps
    /// `write_pty` non-blocking *and* totally ordered, and the blocking happens on a thread
    /// that owns nothing else.
    // ponytail: unbounded queue. It only ever holds what the user typed or pasted, so the
    // ceiling is the size of one paste; bound it if that ever stops being true.
    input: mpsc::Sender<Vec<u8>>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    /// Latest working directory seen via OSC 7 (best-effort; see `cwd` module).
    cwd: Arc<Mutex<Option<String>>>,
    /// Output activity for agent status detection (see `agents` module).
    activity: Arc<Mutex<Activity>>,
    /// Bytes sent to the webview but not yet acked as parsed (see IN_FLIGHT_CAP).
    in_flight: Arc<(Mutex<usize>, Condvar)>,
    /// Set on teardown to unpark the reader/flusher if they're parked on a backpressure cap —
    /// a killed child doesn't wake a thread that's waiting on a condvar rather than the PTY.
    closed: Arc<AtomicBool>,
    /// The buffer the reader parks on; held here only so teardown can notify it.
    pending: Arc<(Mutex<Vec<u8>>, Condvar)>,
}

/// When this session last produced output, plus a small tail of recent bytes (ANSI kept)
/// so the agent monitor can time "working vs idle" and match confirmation prompts.
pub struct Activity {
    pub last_output: Instant,
    pub tail: Vec<u8>,
}

impl Default for Activity {
    fn default() -> Self {
        Self { last_output: Instant::now(), tail: Vec::new() }
    }
}

/// A point-in-time read of one session, for the agent monitor.
pub struct SessionProbe {
    pub id: SessionId,
    pub fg_pid: i32,
    pub quiet: Duration,
    pub tail: Vec<u8>,
    pub cwd: Option<String>,
}

/// Bytes of recent output kept per session for agent detection. Must hold the last several
/// *rendered* lines: agents draw confirmation prompts as boxes, and every glyph carries colour
/// escapes, so 512B truncated a prompt box mid-draw. Detection scopes matching to the trailing
/// lines (see `agents::prompt_region`), so a larger window costs nothing in false positives.
const TAIL_CAP: usize = 8192;

#[derive(Default)]
pub struct Registry(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    next_id: SessionId,
    sessions: HashMap<SessionId, Session>,
}

impl Registry {
    /// Snapshot every live session for the agent monitor: its foreground process-group pid
    /// (whose name reveals the shell vs. an agent CLI), how long it's been quiet, and a tail
    /// of recent output for prompt matching.
    pub fn probe(&self) -> Vec<SessionProbe> {
        let inner = self.0.lock().unwrap();
        let now = Instant::now();
        inner
            .sessions
            .iter()
            .filter_map(|(id, s)| {
                let fg_pid = s.master.process_group_leader()?;
                let a = s.activity.lock().unwrap();
                Some(SessionProbe {
                    id: *id,
                    fg_pid,
                    quiet: now.saturating_duration_since(a.last_output),
                    tail: a.tail.clone(),
                    cwd: s.cwd.lock().unwrap().clone(),
                })
            })
            .collect()
    }
}

/// Detected default shell + args. Interactive **login** shell so PATH/env match the
/// user's real environment (ADR / Q5) — the fix for the macOS "GUI app has no PATH" bug.
fn default_shell() -> (String, Vec<String>) {
    shell_from_env(std::env::var("SHELL").ok())
}

/// Pure core of shell detection (unit-tested): given the `SHELL` env value, pick the
/// shell binary and its interactive-login args. Empty/absent → per-OS default.
fn shell_from_env(shell_env: Option<String>) -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        // Minimal for the skeleton; proper pwsh->powershell->cmd detection comes later.
        let shell = shell_env
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "powershell.exe".to_string());
        (shell, Vec::new())
    }
    #[cfg(not(windows))]
    {
        let shell = shell_env
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/zsh".to_string());
        (shell, vec!["-l".to_string(), "-i".to_string()])
    }
}

/// Take the next output batch from `pending`, clamped to SIZE_CAP, leaving the remainder
/// in order. Taking the whole buffer was fine when the flusher never parked, but under
/// backpressure the reader fills `pending` to PENDING_CAP while the flusher waits — so an
/// unclamped take would ship ~1MB chunks. xterm parses a chunk synchronously before
/// yielding, so that pins the main thread for the whole parse: a latency regression
/// invisible to a memory measurement.
fn take_batch(pending: &mut Vec<u8>) -> Vec<u8> {
    let take = pending.len().min(SIZE_CAP);
    pending.drain(..take).collect()
}

#[tauri::command]
pub fn create_session(
    registry: State<Registry>,
    cols: u16,
    rows: u16,
    channel: Channel<Response>,
    cwd: Option<String>,
    shell: Option<String>,
    args: Option<Vec<String>>,
) -> Result<SessionId, String> {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
        .map_err(|e| e.to_string())?;

    // Config may override the shell binary; login args come from detection either way,
    // unless the caller passes explicit `args` (e.g. a profile) which replace them.
    let (detected, default_args) = default_shell();
    let shell_bin = shell.filter(|s| !s.is_empty()).unwrap_or(detected);
    let args = match args {
        Some(v) if !v.is_empty() => v,
        _ => default_args,
    };
    let mut cmd = CommandBuilder::new(&shell_bin);
    for a in &args {
        cmd.arg(a);
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("TERM_PROGRAM", "nib");
    // Restore into the saved cwd if it still exists, else fall back to home.
    let start_dir = cwd
        .filter(|d| std::path::Path::new(d).is_dir())
        .or_else(|| crate::fs::home_dir().ok());
    if let Some(dir) = start_dir {
        cmd.cwd(dir);
    }

    let mut child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    let killer = child.clone_killer();
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;

    // Writer thread: owns the master's write half and drains the input queue in order. Exits
    // when the Sender drops with the Session (close_session), which ends the `for` loop.
    let (input_tx, input_rx) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        for data in input_rx {
            if writer.write_all(&data).is_err() || writer.flush().is_err() {
                break;
            }
        }
    });

    // Output pipeline (ADR-0002 raw bytes + ADR-0003 coalescing):
    //   reader thread  — blocking PTY reads → append to `pending`, notify.
    //   flusher thread — drains `pending` in coalesced batches (SIZE_CAP or TIME_CAP)
    //                    and sends each as one raw-byte Response over the channel.
    let pending: Arc<(Mutex<Vec<u8>>, Condvar)> =
        Arc::new((Mutex::new(Vec::with_capacity(READ_BUF)), Condvar::new()));
    let done = Arc::new(AtomicBool::new(false));
    // Set when the output channel dies (webview gone / session torn down), so a thread parked
    // on a backpressure cap wakes up and exits instead of waiting for an ack that never comes.
    let closed = Arc::new(AtomicBool::new(false));
    let in_flight: Arc<(Mutex<usize>, Condvar)> = Arc::new((Mutex::new(0), Condvar::new()));

    let cwd_cell: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let activity: Arc<Mutex<Activity>> = Arc::new(Mutex::new(Activity::default()));

    let pending_r = pending.clone();
    let done_r = done.clone();
    let closed_r = closed.clone();
    let cwd_r = cwd_cell.clone();
    let activity_r = activity.clone();
    thread::spawn(move || {
        let mut buf = [0u8; READ_BUF];
        let mut osc7 = Osc7Scanner::default();
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    // Track cwd (OSC 7) before the bytes are consumed downstream.
                    osc7.feed(&buf[..n], |path| {
                        *cwd_r.lock().unwrap() = Some(path);
                    });
                    // Record output activity + keep a bounded tail for status detection.
                    {
                        let mut a = activity_r.lock().unwrap();
                        a.last_output = Instant::now();
                        a.tail.extend_from_slice(&buf[..n]);
                        let overflow = a.tail.len().saturating_sub(TAIL_CAP);
                        if overflow > 0 {
                            a.tail.drain(..overflow);
                        }
                    }
                    let (lock, cv) = &*pending_r;
                    let mut guard = lock.lock().unwrap();
                    // Backpressure: stop draining the PTY master while the buffer is full. The
                    // tty's own buffer then fills and the kernel blocks the writing process —
                    // the throttle a real terminal gets for free by simply not reading.
                    while guard.len() >= PENDING_CAP && !closed_r.load(Ordering::Relaxed) {
                        let (g, _) = cv.wait_timeout(guard, BACKPRESSURE_TICK).unwrap();
                        guard = g;
                    }
                    guard.extend_from_slice(&buf[..n]);
                    drop(guard);
                    cv.notify_one();
                }
            }
        }
        done_r.store(true, Ordering::Relaxed);
        pending_r.1.notify_one();
        let _ = child.wait();
    });

    let in_flight_f = in_flight.clone();
    let closed_f = closed.clone();
    let pending_s = pending.clone();
    thread::spawn(move || {
        let (lock, cv) = &*pending;
        let mut exited = false;
        loop {
            // Wait for the webview to catch up before queueing more. Without this the send
            // below is fire-and-forget into an unbounded queue (see IN_FLIGHT_CAP).
            {
                let (flock, fcv) = &*in_flight_f;
                let mut sent = flock.lock().unwrap();
                while *sent >= IN_FLIGHT_CAP && !closed_f.load(Ordering::Relaxed) {
                    let (s, _) = fcv.wait_timeout(sent, BACKPRESSURE_TICK).unwrap();
                    sent = s;
                }
            }
            let mut guard = lock.lock().unwrap();
            // Idle: block (no spin) until the reader delivers bytes or the PTY closes.
            while guard.is_empty() && !done.load(Ordering::Relaxed) {
                guard = cv.wait(guard).unwrap();
            }
            if guard.is_empty() {
                exited = true; // done + drained: the shell is gone
                break;
            }
            // Coalesce: keep accumulating until SIZE_CAP bytes or TIME_CAP elapsed.
            let deadline = Instant::now() + TIME_CAP;
            while guard.len() < SIZE_CAP {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (g, res) = cv.wait_timeout(guard, deadline - now).unwrap();
                guard = g;
                if res.timed_out() {
                    break;
                }
            }
            let batch = take_batch(&mut guard);
            drop(guard);
            // The reader may be parked waiting for room — draining freed some.
            cv.notify_one();

            let n = batch.len();
            *in_flight_f.0.lock().unwrap() += n;
            if channel.send(Response::new(batch)).is_err() {
                break;
            }
        }
        // An empty batch is the exit signal: real batches are never empty, and sending it on
        // the same channel guarantees it lands after the last byte of output.
        if exited {
            let _ = channel.send(Response::new(Vec::new()));
        }
        // Unpark the reader if it's stuck at PENDING_CAP — nothing will drain this session
        // again. (No notify on `in_flight`: this thread is its only waiter.)
        closed_f.store(true, Ordering::Relaxed);
        pending.1.notify_one();
    });

    let mut inner = registry.0.lock().unwrap();
    inner.next_id += 1;
    let id = inner.next_id;
    inner
        .sessions
        .insert(id, Session {
            input: input_tx,
            master: pair.master,
            killer,
            cwd: cwd_cell,
            activity,
            in_flight,
            closed,
            pending: pending_s,
        });
    Ok(id)
}

/// The frontend calls this once xterm.js has parsed a batch, releasing that many bytes of the
/// session's flow-control window (see IN_FLIGHT_CAP). Deliberately *not* `async`: it's a lock
/// and a subtraction, and spawning a task per output batch would cost more than it does.
#[tauri::command]
pub fn ack_pty(registry: State<Registry>, id: SessionId, n: usize) {
    let in_flight = {
        let inner = registry.0.lock().unwrap();
        match inner.sessions.get(&id) {
            Some(s) => Arc::clone(&s.in_flight),
            None => return, // session closed while a batch was still in the webview
        }
    };
    let (lock, cv) = &*in_flight;
    let mut sent = lock.lock().unwrap();
    *sent = sent.saturating_sub(n);
    cv.notify_one();
}

/// Queue input for the shell. Deliberately a plain (main-thread) command: it only hands the
/// bytes to the session's writer thread, so it never blocks — and staying on the main thread is
/// what guarantees keystrokes reach the PTY in the order the webview sent them. Making this
/// `(async)` would spawn a task per keystroke, and concurrent tasks racing for the writer can
/// deliver characters out of order.
#[tauri::command]
pub fn write_pty(registry: State<Registry>, id: SessionId, data: String) -> Result<(), String> {
    let inner = registry.0.lock().unwrap();
    if let Some(s) = inner.sessions.get(&id) {
        // Fails only if the writer thread is gone (session tearing down) — nothing to do.
        let _ = s.input.send(data.into_bytes());
    }
    Ok(())
}

/// Like `write_pty`, but raw bytes: xterm's `onBinary` emits non-UTF-8 data (legacy X10 mouse
/// reports past column 95), which a `String` would re-encode into the wrong bytes.
#[tauri::command]
pub fn write_pty_bytes(registry: State<Registry>, id: SessionId, data: Vec<u8>) {
    let inner = registry.0.lock().unwrap();
    if let Some(s) = inner.sessions.get(&id) {
        let _ = s.input.send(data);
    }
}

#[tauri::command]
pub fn resize_pty(
    registry: State<Registry>,
    id: SessionId,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let inner = registry.0.lock().unwrap();
    if let Some(s) = inner.sessions.get(&id) {
        s.master
            .resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn close_session(registry: State<Registry>, id: SessionId) {
    let mut inner = registry.0.lock().unwrap();
    if let Some(mut s) = inner.sessions.remove(&id) {
        let _ = s.killer.kill();
        // Killing the child wakes the reader only if it's blocked *reading*. If it (or the
        // flusher) is parked on a backpressure cap — closing a tab mid-firehose — the condvar
        // is the only way out, and without this both threads would park forever.
        s.closed.store(true, Ordering::Relaxed);
        s.pending.1.notify_one();
        s.in_flight.1.notify_one();
    }
}

/// Live working directory of a session. Prefers the foreground process's real cwd (reliable,
/// needs no shell config); falls back to the last OSC 7 path. Drives the tab folder name, the
/// status-bar path, the explorer root, and tab-layout persistence.
#[tauri::command]
pub fn session_cwd(registry: State<Registry>, id: SessionId) -> Option<String> {
    // Grab the pid + OSC7 fallback under the lock, then resolve the cwd with the lock released.
    let (fg_pid, osc7) = {
        let inner = registry.0.lock().unwrap();
        let s = inner.sessions.get(&id)?;
        let pair = (s.master.process_group_leader(), s.cwd.lock().unwrap().clone());
        pair
    };
    fg_pid.and_then(cwd_of_pid).or(osc7)
}

/// macOS: a process's cwd via `proc_pidinfo(PROC_PIDVNODEPATHINFO)` — an in-process syscall,
/// no fork/exec. This runs per-tab on the ~1.2s UI poll, so the old `lsof` subprocess-per-call
/// was the dominant idle cost (fan spin / battery); this removes it.
#[cfg(target_os = "macos")]
fn cwd_of_pid(pid: i32) -> Option<String> {
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            &mut info as *mut _ as *mut libc::c_void,
            size,
        )
    };
    if n < size {
        return None; // call failed / short read
    }
    // The kernel writes the cwd (up to MAXPATHLEN) starting at pvi_cdir.vip_path, but libc
    // types that field as a short array — so read from its offset up to the struct's end
    // (same allocation, so sound) rather than the array's declared length.
    let base = &info as *const _ as *const u8;
    let start = info.pvi_cdir.vip_path.as_ptr() as *const u8;
    let offset = start as usize - base as usize;
    let avail = (size as usize - offset).min(libc::MAXPATHLEN as usize);
    let bytes = unsafe { std::slice::from_raw_parts(start, avail) };
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    (end > 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// Other Unix (Linux/BSD with procfs): read the `/proc/<pid>/cwd` symlink — no subprocess.
#[cfg(all(unix, not(target_os = "macos")))]
fn cwd_of_pid(pid: i32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/cwd"))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(windows)]
fn cwd_of_pid(_pid: i32) -> Option<String> {
    None // no cheap equivalent; the OSC 7 fallback covers it
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn shell_uses_env_with_interactive_login_args() {
        let (shell, args) = shell_from_env(Some("/bin/bash".to_string()));
        assert_eq!(shell, "/bin/bash");
        assert_eq!(args, vec!["-l".to_string(), "-i".to_string()]);
    }

    #[cfg(not(windows))]
    #[test]
    fn shell_falls_back_when_absent_or_empty() {
        assert_eq!(shell_from_env(None).0, "/bin/zsh");
        assert_eq!(shell_from_env(Some(String::new())).0, "/bin/zsh");
    }

    #[cfg(windows)]
    #[test]
    fn shell_defaults_to_powershell_when_absent() {
        assert_eq!(shell_from_env(None).0, "powershell.exe");
    }

    // Catches the shipped latency regression where the flusher took the *whole* pending
    // buffer: under backpressure `pending` fills to PENDING_CAP (~1MB) while the flusher is
    // parked, and an unclamped take ships ~1MB chunks that xterm.js parses synchronously,
    // pinning the UI thread. The clamp must cap a batch at SIZE_CAP and leave the rest —
    // byte-for-byte in order, so nothing is dropped or reordered across the split.
    #[test]
    fn take_batch_clamps_to_size_cap_and_preserves_remainder_order() {
        // Cycling pattern so a wrong split point or reordering changes actual byte values,
        // not just lengths.
        let total = SIZE_CAP + 100;
        let mut pending: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();

        let batch = take_batch(&mut pending);

        assert_eq!(batch.len(), SIZE_CAP, "batch must be clamped to SIZE_CAP");
        assert_eq!(pending.len(), 100, "remainder must stay buffered");
        // The batch is the original prefix...
        assert!(batch.iter().enumerate().all(|(i, &b)| b == (i % 251) as u8));
        // ...and the remainder is exactly the suffix, in order.
        assert!(pending
            .iter()
            .enumerate()
            .all(|(i, &b)| b == ((SIZE_CAP + i) % 251) as u8));
    }

    // A batch below the cap goes out whole — coalescing must not hold bytes back once the
    // flusher decides to flush.
    #[test]
    fn take_batch_takes_small_buffer_whole() {
        let mut pending: Vec<u8> = (0..100u8).collect();
        let batch = take_batch(&mut pending);
        assert_eq!(batch, (0..100u8).collect::<Vec<u8>>());
        assert!(pending.is_empty());
    }

    // The flusher's loop guarantees non-empty, but the function must not panic on the
    // degenerate case (e.g. `drain(..take)` with a bad range would).
    #[test]
    fn take_batch_on_empty_buffer_yields_empty() {
        let mut pending: Vec<u8> = Vec::new();
        assert!(take_batch(&mut pending).is_empty());
        assert!(pending.is_empty());
    }

    // Exercises the FFI/procfs cwd lookup against this process's own pid — proves the syscall
    // path actually returns the real cwd, not just that it compiles.
    #[cfg(unix)]
    #[test]
    fn cwd_of_self_matches_current_dir() {
        let pid = std::process::id() as i32;
        let want = std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap();
        let got = cwd_of_pid(pid).expect("cwd_of_pid returned None for self");
        let got = std::fs::canonicalize(got).unwrap();
        assert_eq!(got, want);
    }
}
