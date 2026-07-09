//! Session registry + PTY commands (walking skeleton).
//!
//! Backend owns every Session, keyed by a stable id, independent of the Tab UI
//! (ADR-0004). Output streams over a per-Session Tauri Channel; input arrives via
//! `write_pty`. Output is forwarded immediately for now — coalescing (ADR-0003) and
//! raw-byte transport (ADR-0002) land in the next build step.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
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

struct Session {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    /// Latest working directory seen via OSC 7 (best-effort; see `cwd` module).
    cwd: Arc<Mutex<Option<String>>>,
    /// Output activity for agent status detection (see `agents` module).
    activity: Arc<Mutex<Activity>>,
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

const TAIL_CAP: usize = 512;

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

fn home_dir() -> Option<String> {
    std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok()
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
        .or_else(home_dir);
    if let Some(dir) = start_dir {
        cmd.cwd(dir);
    }

    let mut child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    let killer = child.clone_killer();
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;

    // Output pipeline (ADR-0002 raw bytes + ADR-0003 coalescing):
    //   reader thread  — blocking PTY reads → append to `pending`, notify.
    //   flusher thread — drains `pending` in coalesced batches (SIZE_CAP or TIME_CAP)
    //                    and sends each as one raw-byte Response over the channel.
    let pending: Arc<(Mutex<Vec<u8>>, Condvar)> =
        Arc::new((Mutex::new(Vec::with_capacity(READ_BUF)), Condvar::new()));
    let done = Arc::new(AtomicBool::new(false));

    let cwd_cell: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let activity: Arc<Mutex<Activity>> = Arc::new(Mutex::new(Activity::default()));

    let pending_r = pending.clone();
    let done_r = done.clone();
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
                    lock.lock().unwrap().extend_from_slice(&buf[..n]);
                    cv.notify_one();
                }
            }
        }
        done_r.store(true, Ordering::Relaxed);
        pending_r.1.notify_one();
        let _ = child.wait();
    });

    thread::spawn(move || {
        let (lock, cv) = &*pending;
        loop {
            let mut guard = lock.lock().unwrap();
            // Idle: block (no spin) until the reader delivers bytes or the PTY closes.
            while guard.is_empty() && !done.load(Ordering::Relaxed) {
                guard = cv.wait(guard).unwrap();
            }
            if guard.is_empty() {
                break; // done + drained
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
            let batch = std::mem::take(&mut *guard);
            drop(guard);
            if channel.send(Response::new(batch)).is_err() {
                break;
            }
        }
    });

    let mut inner = registry.0.lock().unwrap();
    inner.next_id += 1;
    let id = inner.next_id;
    inner
        .sessions
        .insert(id, Session { writer, master: pair.master, killer, cwd: cwd_cell, activity });
    Ok(id)
}

#[tauri::command]
pub fn write_pty(registry: State<Registry>, id: SessionId, data: String) -> Result<(), String> {
    let mut inner = registry.0.lock().unwrap();
    if let Some(s) = inner.sessions.get_mut(&id) {
        s.writer.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        s.writer.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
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
