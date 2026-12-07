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

const SIZE_CAP: usize = 64 * 1024;
const TIME_CAP: Duration = Duration::from_millis(6);
const READ_BUF: usize = 8192;

const IN_FLIGHT_CAP: usize = 1024 * 1024;
const PENDING_CAP: usize = 1024 * 1024;
const BACKPRESSURE_TICK: Duration = Duration::from_millis(100);

struct Session {
    input: mpsc::Sender<Vec<u8>>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    cwd: Arc<Mutex<Option<String>>>,
    activity: Arc<Mutex<Activity>>,
    in_flight: Arc<(Mutex<usize>, Condvar)>,
    closed: Arc<AtomicBool>,
    pending: Arc<(Mutex<Vec<u8>>, Condvar)>,
}

pub struct Activity {
    pub last_output: Instant,
    pub tail: Vec<u8>,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            last_output: Instant::now(),
            tail: Vec::new(),
        }
    }
}

pub struct SessionProbe {
    pub id: SessionId,
    pub fg_pid: i32,
    pub quiet: Duration,
    pub tail: Vec<u8>,
    pub cwd: Option<String>,
}

const TAIL_CAP: usize = 8192;

#[derive(Default)]
pub struct Registry(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    next_id: SessionId,
    sessions: HashMap<SessionId, Session>,
}

impl Registry {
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

fn default_shell() -> (String, Vec<String>) {
    shell_from_env(std::env::var("SHELL").ok())
}

fn shell_from_env(shell_env: Option<String>) -> (String, Vec<String>) {
    #[cfg(windows)]
    {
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
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| e.to_string())?;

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

    let (input_tx, input_rx) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        for data in input_rx {
            if writer.write_all(&data).is_err() || writer.flush().is_err() {
                break;
            }
        }
    });

    let pending: Arc<(Mutex<Vec<u8>>, Condvar)> =
        Arc::new((Mutex::new(Vec::with_capacity(READ_BUF)), Condvar::new()));
    let done = Arc::new(AtomicBool::new(false));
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
                    osc7.feed(&buf[..n], |path| {
                        *cwd_r.lock().unwrap() = Some(path);
                    });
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
            {
                let (flock, fcv) = &*in_flight_f;
                let mut sent = flock.lock().unwrap();
                while *sent >= IN_FLIGHT_CAP && !closed_f.load(Ordering::Relaxed) {
                    let (s, _) = fcv.wait_timeout(sent, BACKPRESSURE_TICK).unwrap();
                    sent = s;
                }
            }
            let mut guard = lock.lock().unwrap();
            while guard.is_empty() && !done.load(Ordering::Relaxed) {
                guard = cv.wait(guard).unwrap();
            }
            if guard.is_empty() {
                exited = true;
                break;
            }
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
            cv.notify_one();

            let n = batch.len();
            *in_flight_f.0.lock().unwrap() += n;
            if channel.send(Response::new(batch)).is_err() {
                break;
            }
        }
        if exited {
            let _ = channel.send(Response::new(Vec::new()));
        }
        closed_f.store(true, Ordering::Relaxed);
        pending.1.notify_one();
    });

    let mut inner = registry.0.lock().unwrap();
    inner.next_id += 1;
    let id = inner.next_id;
    inner.sessions.insert(
        id,
        Session {
            input: input_tx,
            master: pair.master,
            killer,
            cwd: cwd_cell,
            activity,
            in_flight,
            closed,
            pending: pending_s,
        },
    );
    Ok(id)
}

#[tauri::command]
pub fn ack_pty(registry: State<Registry>, id: SessionId, n: usize) {
    let in_flight = {
        let inner = registry.0.lock().unwrap();
        match inner.sessions.get(&id) {
            Some(s) => Arc::clone(&s.in_flight),
            None => return,
        }
    };
    let (lock, cv) = &*in_flight;
    let mut sent = lock.lock().unwrap();
    *sent = sent.saturating_sub(n);
    cv.notify_one();
}

#[tauri::command]
pub fn write_pty(registry: State<Registry>, id: SessionId, data: String) -> Result<(), String> {
    let inner = registry.0.lock().unwrap();
    if let Some(s) = inner.sessions.get(&id) {
        let _ = s.input.send(data.into_bytes());
    }
    Ok(())
}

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
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn close_session(registry: State<Registry>, id: SessionId) {
    let mut inner = registry.0.lock().unwrap();
    if let Some(mut s) = inner.sessions.remove(&id) {
        let _ = s.killer.kill();
        s.closed.store(true, Ordering::Relaxed);
        s.pending.1.notify_one();
        s.in_flight.1.notify_one();
    }
}

#[tauri::command]
pub fn session_cwd(registry: State<Registry>, id: SessionId) -> Option<String> {
    let (fg_pid, osc7) = {
        let inner = registry.0.lock().unwrap();
        let s = inner.sessions.get(&id)?;
        let pair = (
            s.master.process_group_leader(),
            s.cwd.lock().unwrap().clone(),
        );
        pair
    };
    fg_pid.and_then(cwd_of_pid).or(osc7)
}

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
        return None;
    }
    let base = &info as *const _ as *const u8;
    let start = info.pvi_cdir.vip_path.as_ptr() as *const u8;
    let offset = start as usize - base as usize;
    let avail = (size as usize - offset).min(libc::MAXPATHLEN as usize);
    let bytes = unsafe { std::slice::from_raw_parts(start, avail) };
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    (end > 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn cwd_of_pid(pid: i32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/cwd"))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(windows)]
fn cwd_of_pid(_pid: i32) -> Option<String> {
    None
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

    #[test]
    fn take_batch_clamps_to_size_cap_and_preserves_remainder_order() {
        let total = SIZE_CAP + 100;
        let mut pending: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();

        let batch = take_batch(&mut pending);

        assert_eq!(batch.len(), SIZE_CAP, "batch must be clamped to SIZE_CAP");
        assert_eq!(pending.len(), 100, "remainder must stay buffered");
        assert!(batch.iter().enumerate().all(|(i, &b)| b == (i % 251) as u8));
        assert!(pending
            .iter()
            .enumerate()
            .all(|(i, &b)| b == ((SIZE_CAP + i) % 251) as u8));
    }

    #[test]
    fn take_batch_takes_small_buffer_whole() {
        let mut pending: Vec<u8> = (0..100u8).collect();
        let batch = take_batch(&mut pending);
        assert_eq!(batch, (0..100u8).collect::<Vec<u8>>());
        assert!(pending.is_empty());
    }

    #[test]
    fn take_batch_on_empty_buffer_yields_empty() {
        let mut pending: Vec<u8> = Vec::new();
        assert!(take_batch(&mut pending).is_empty());
        assert!(pending.is_empty());
    }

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
