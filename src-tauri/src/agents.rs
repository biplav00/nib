use std::collections::HashMap;
use std::thread;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::pty::{Registry, SessionId};

const AGENTS: &[&str] = &[
    "claude", "codex", "aider", "gemini", "cursor", "ollama", "goose", "opencode", "crush",
];

const BLOCK_PATTERNS: &[&str] = &[
    "(y/n)",
    "[y/n]",
    "y/n]",
    "yes/no",
    "do you want to proceed",
    "do you want to continue",
    "continue?",
    "proceed?",
    "press enter to continue",
    "overwrite?",
    "(yes/no)",
];

const WORK_PATTERNS: &[&str] = &[
    "esc to interrupt",
    "esc to cancel",
    "ctrl+c to cancel",
    "ctrl-c to cancel",
    "esc to stop",
    "thinking",
    "generating",
    "working…",
    "working...",
];

const SPINNER_FRAMES: &[char] = &[
    '⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏', '⣾', '⣽', '⣻', '⢿', '⡿', '⣟', '⣯', '⣷',
];

const POLL: Duration = Duration::from_millis(800);
const WORKING_WINDOW: Duration = Duration::from_secs(4);
const DONE_LINGER: Duration = Duration::from_secs(5);
const IDLE_HOLD_POLLS: u8 = 1;

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Working,
    Idle,
    Blocked,
    Done,
}

#[derive(Serialize, Clone, PartialEq)]
pub struct AgentInfo {
    session_id: SessionId,
    name: String,
    status: Status,
    cwd: Option<String>,
    status_since_ms: u64,
}

fn agent_for(comm: &str) -> Option<&'static str> {
    let base = comm.trim().trim_start_matches('-');
    let base = base.rsplit('/').next().unwrap_or(base);
    AGENTS
        .iter()
        .copied()
        .find(|a| base.eq_ignore_ascii_case(a))
}

fn drop_leading_orphan_csi(bytes: &[u8]) -> &[u8] {
    if bytes.first() == Some(&0x1b) {
        return bytes;
    }
    let mut i = 0;
    if bytes.first() == Some(&b'[') {
        i = 1;
    }
    let start = i;
    let mut semi = false;
    while i < bytes.len() && matches!(bytes[i], b'0'..=b'9' | b';' | b'?') {
        if bytes[i] == b';' {
            semi = true;
        }
        i += 1;
    }
    if i > start && semi && i < bytes.len() && (0x40..=0x7e).contains(&bytes[i]) {
        &bytes[i + 1..]
    } else {
        bytes
    }
}

const MAX_COL: usize = 4096;

fn strip_ansi(bytes: &[u8]) -> String {
    let bytes = drop_leading_orphan_csi(bytes);
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut col: usize = 0;
    let pad_to = |out: &mut Vec<u8>, col: &mut usize, target: usize| {
        let target = target.min(*col + MAX_COL);
        while *col < target {
            out.push(b' ');
            *col += 1;
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            i += 1;
            match bytes.get(i) {
                Some(b'[') => {
                    i += 1;
                    let params_start = i;
                    while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                        i += 1;
                    }
                    let final_byte = bytes.get(i).copied();
                    let params: Vec<Option<usize>> = std::str::from_utf8(&bytes[params_start..i])
                        .unwrap_or("")
                        .split(';')
                        .map(|s| s.parse().ok())
                        .collect();
                    let n = params.first().copied().flatten();
                    match final_byte {
                        Some(b'G') | Some(b'`') => {
                            let target = n.unwrap_or(1).saturating_sub(1);
                            pad_to(&mut out, &mut col, target);
                        }
                        Some(b'C') => {
                            let target = col.saturating_add(n.unwrap_or(1));
                            pad_to(&mut out, &mut col, target);
                        }
                        Some(b'H') | Some(b'f') => {
                            out.push(b'\n');
                            col = 0;
                            let target = params.get(1).copied().flatten().unwrap_or(1);
                            pad_to(&mut out, &mut col, target.saturating_sub(1));
                        }
                        _ => {}
                    }
                    i += 1;
                }
                Some(b']') => {
                    i += 1;
                    while i < bytes.len() && bytes[i] != 0x07 {
                        if bytes[i] == 0x1b && bytes.get(i + 1) == Some(&b'\\') {
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        } else if bytes[i] == b'\r' {
            out.push(b'\n');
            col = 0;
            i += 1;
        } else {
            if bytes[i] == b'\n' {
                col = 0;
            } else if bytes[i] & 0xc0 != 0x80 {
                col += 1;
            }
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const PROMPT_LINES: usize = 6;

fn prompt_region(tail: &[u8]) -> String {
    let text = strip_ansi(tail);
    let mut lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.len().saturating_sub(PROMPT_LINES);
    lines.drain(..start);
    lines.join("\n").to_lowercase()
}

fn osc_title(tail: &[u8]) -> String {
    let mut title = String::new();
    let mut i = 0;
    while i + 1 < tail.len() {
        if tail[i] == 0x1b && tail[i + 1] == b']' {
            let ps_start = i + 2;
            let mut j = ps_start;
            while j < tail.len() && tail[j].is_ascii_digit() {
                j += 1;
            }
            if matches!(&tail[ps_start..j], b"0" | b"1" | b"2") && tail.get(j) == Some(&b';') {
                let text_start = j + 1;
                let mut k = text_start;
                while k < tail.len() && tail[k] != 0x07 {
                    if tail[k] == 0x1b && tail.get(k + 1) == Some(&b'\\') {
                        break;
                    }
                    k += 1;
                }
                title = String::from_utf8_lossy(&tail[text_start..k]).into_owned();
                i = k;
                continue;
            }
        }
        i += 1;
    }
    title
}

fn status_of(quiet: Duration, region: &str, title: &str) -> Status {
    if BLOCK_PATTERNS.iter().any(|p| region.contains(p)) {
        Status::Blocked
    } else if says_working(region, title) || quiet < WORKING_WINDOW {
        Status::Working
    } else {
        Status::Idle
    }
}

fn says_working(region: &str, title: &str) -> bool {
    let claims = |s: &str| {
        WORK_PATTERNS.iter().any(|p| s.contains(p))
            || s.chars().any(|c| SPINNER_FRAMES.contains(&c))
    };
    claims(region) || claims(&title.to_lowercase())
}

fn debounce_idle(prev: Option<Status>, raw: Status, pending: &mut u8) -> Status {
    if raw == Status::Idle && prev == Some(Status::Working) && *pending < IDLE_HOLD_POLLS {
        *pending += 1;
        return Status::Working;
    }
    *pending = 0;
    raw
}

fn comm_for_pids(pids: &[i32]) -> HashMap<i32, String> {
    let mut out = HashMap::new();
    if pids.is_empty() {
        return out;
    }
    let list = pids
        .iter()
        .map(i32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    if let Ok(o) = std::process::Command::new("ps")
        .args(["-o", "pid=,comm=", "-p", &list])
        .output()
    {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some((pid, comm)) = line.trim().split_once(char::is_whitespace) {
                if let Ok(pid) = pid.trim().parse::<i32>() {
                    out.insert(pid, comm.trim().to_string());
                }
            }
        }
    }
    out
}

fn reconcile_done(
    prev_live: &HashMap<SessionId, AgentInfo>,
    live: &HashMap<SessionId, AgentInfo>,
    done: &mut HashMap<SessionId, (AgentInfo, SystemTime)>,
    now: SystemTime,
    now_ms: u64,
) {
    done.retain(|id, (_, deadline)| *deadline > now && !live.contains_key(id));
    for (id, info) in prev_live {
        if !live.contains_key(id) && !done.contains_key(id) {
            let entry = AgentInfo {
                status: Status::Done,
                status_since_ms: now_ms,
                ..info.clone()
            };
            done.insert(*id, (entry, now + DONE_LINGER));
        }
    }
}

pub fn spawn_monitor(app: AppHandle) {
    thread::spawn(move || {
        let mut last: Vec<AgentInfo> = Vec::new();
        let mut status_since: HashMap<SessionId, (Status, u64)> = HashMap::new();
        let mut prev_live: HashMap<SessionId, AgentInfo> = HashMap::new();
        let mut done: HashMap<SessionId, (AgentInfo, SystemTime)> = HashMap::new();
        let mut idle_pending: HashMap<SessionId, u8> = HashMap::new();
        loop {
            thread::sleep(POLL);
            let probes = app.state::<Registry>().probe();
            let pids: Vec<i32> = probes.iter().map(|p| p.fg_pid).collect();
            let comms = comm_for_pids(&pids);
            let now = SystemTime::now();
            let now_ms = now
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let mut live: HashMap<SessionId, AgentInfo> = HashMap::new();
            for p in &probes {
                let Some(name) = comms.get(&p.fg_pid).and_then(|c| agent_for(c)) else {
                    continue;
                };
                let raw = status_of(p.quiet, &prompt_region(&p.tail), &osc_title(&p.tail));
                let prev = status_since.get(&p.id).map(|(s, _)| *s);
                let status = debounce_idle(prev, raw, idle_pending.entry(p.id).or_insert(0));
                let since = match status_since.get(&p.id) {
                    Some((prev, ms)) if *prev == status => *ms,
                    _ => now_ms,
                };
                live.insert(
                    p.id,
                    AgentInfo {
                        session_id: p.id,
                        name: name.to_string(),
                        status,
                        cwd: p.cwd.clone(),
                        status_since_ms: since,
                    },
                );
            }
            idle_pending.retain(|id, _| live.contains_key(id));
            reconcile_done(&prev_live, &live, &mut done, now, now_ms);
            status_since = live
                .values()
                .map(|a| (a.session_id, (a.status, a.status_since_ms)))
                .collect();
            prev_live = live.clone();
            let mut current: Vec<AgentInfo> = live
                .into_values()
                .chain(done.values().map(|(a, _)| a.clone()))
                .collect();
            current.sort_by_key(|a| a.session_id);
            if current != last {
                last = current.clone();
                let _ = app.emit("agents-changed", &current);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        agent_for, debounce_idle, osc_title, prompt_region, reconcile_done, status_of, strip_ansi,
        AgentInfo, Status, DONE_LINGER, MAX_COL, WORKING_WINDOW,
    };
    use crate::pty::SessionId;
    use std::collections::HashMap;
    use std::time::{Duration, SystemTime};

    fn agent(id: SessionId) -> AgentInfo {
        AgentInfo {
            session_id: id,
            name: "claude".to_string(),
            status: Status::Working,
            cwd: Some("/tmp".to_string()),
            status_since_ms: 1000,
        }
    }

    fn live_map(ids: &[SessionId]) -> HashMap<SessionId, AgentInfo> {
        ids.iter().map(|&id| (id, agent(id))).collect()
    }

    #[test]
    fn matches_known_agents_ignoring_path_dash_and_case() {
        assert_eq!(agent_for("claude"), Some("claude"));
        assert_eq!(agent_for("/usr/local/bin/Codex"), Some("codex"));
        assert_eq!(agent_for("-claude"), Some("claude"));
        assert_eq!(agent_for("opencode"), Some("opencode"));
    }

    #[test]
    fn ignores_shells_and_unknowns() {
        assert_eq!(agent_for("-zsh"), None);
        assert_eq!(agent_for("/bin/bash"), None);
        assert_eq!(agent_for("htop"), None);
        assert_eq!(agent_for(""), None);
    }

    #[test]
    fn strips_ansi_to_plain_text() {
        let raw = b"\x1b[1;33mContinue? (y/n)\x1b[0m";
        assert_eq!(strip_ansi(raw), "Continue? (y/n)");
        assert_eq!(strip_ansi(b"\x1b]0;title\x07done"), "done");
    }

    #[test]
    fn strips_decapitated_csi_at_tail_start() {
        assert_eq!(
            strip_ansi(b";189;147;249mOpus 4.8 (1M context)"),
            "Opus 4.8 (1M context)"
        );
        assert_eq!(strip_ansi(b"[38;2;0;0;0mtext"), "text");
        assert_eq!(strip_ansi(b"12packages installed"), "12packages installed");
    }

    #[test]
    fn status_working_when_recent() {
        assert_eq!(
            status_of(Duration::from_millis(100), "generating...", ""),
            Status::Working
        );
    }

    #[test]
    fn status_idle_when_quiet_at_prompt() {
        assert_eq!(
            status_of(WORKING_WINDOW + Duration::from_secs(1), "$ ", ""),
            Status::Idle
        );
    }

    #[test]
    fn status_blocked_beats_recent_output() {
        assert_eq!(
            status_of(Duration::from_millis(50), "continue? (y/n)", ""),
            Status::Blocked
        );
        assert_eq!(
            status_of(Duration::from_secs(9), "overwrite?", ""),
            Status::Blocked
        );
    }

    #[test]
    fn column_jumps_become_spaces_not_welded_words() {
        let raw = b"\x1b[1GEnter\x1b[7Gto\x1b[10Gconfirm\x1b[18G\xc2\xb7\x1b[20GEsc\x1b[24Gto\x1b[27Gcancel";
        let out = strip_ansi(raw);
        assert_eq!(out, "Enter to confirm · Esc to cancel");
    }

    #[test]
    fn oversized_column_jump_is_clamped_not_gigabytes() {
        assert!(strip_ansi(b"\x1b[999999999GX").len() <= MAX_COL + 2);
        assert!(strip_ansi(b"a\x1b[18446744073709551615CX").len() <= MAX_COL + 2);
        assert!(strip_ansi(b"\x1b[1;999999999HX").len() <= MAX_COL + 3);
    }

    #[test]
    fn cursor_forward_becomes_spaces() {
        assert_eq!(strip_ansi(b"a\x1b[3Cb"), "a   b");
        assert_eq!(strip_ansi(b"a\x1b[Cb"), "a b");
    }

    #[test]
    fn column_tracking_survives_colour_and_newlines() {
        assert_eq!(strip_ansi(b"\x1b[32mok\x1b[0m\x1b[6Gnext"), "ok   next");
        assert_eq!(strip_ansi(b"one\nx\x1b[4Gy"), "one\nx  y");
        assert_eq!(strip_ansi(b"abcdef\x1b[2Gz"), "abcdefz");
    }

    #[test]
    fn silent_thinking_agent_is_working_not_idle() {
        let quiet = WORKING_WINDOW + Duration::from_secs(60);
        let region = prompt_region("✻ Cogitating… (47s · esc to interrupt)".as_bytes());
        assert_eq!(status_of(quiet, &region, ""), Status::Working);

        let region = prompt_region("⠹ Running tests".as_bytes());
        assert_eq!(status_of(quiet, &region, ""), Status::Working);
    }

    #[test]
    fn quiet_agent_claiming_nothing_is_idle() {
        let region = prompt_region("│ > Try \"fix the lint errors\"".as_bytes());
        assert_eq!(
            status_of(WORKING_WINDOW + Duration::from_secs(1), &region, ""),
            Status::Idle
        );
    }

    #[test]
    fn blocked_beats_a_working_claim() {
        let region = prompt_region(
            "│ Do you want to proceed? │\n│ ❯ 1. Yes │\n(esc to interrupt)".as_bytes(),
        );
        assert_eq!(
            status_of(Duration::from_millis(10), &region, ""),
            Status::Blocked
        );
    }

    #[test]
    fn strip_ansi_preserves_utf8() {
        let raw = "╭─ Continue? ─╮ ✓ ❯".as_bytes();
        assert_eq!(strip_ansi(raw), "╭─ Continue? ─╮ ✓ ❯");
        assert_eq!(strip_ansi(b"\x1b[32m\xe2\x9c\x93 ok\x1b[0m"), "✓ ok");
    }

    #[test]
    fn answered_prompt_does_not_stay_blocked() {
        let tail = b"Continue? (y/n)\ny\nReading files\nEditing src/main.rs\nRunning tests\n\
                     All tests passed\nWriting summary\nDone with step 1\n";
        let region = prompt_region(tail);
        assert!(
            !region.contains("(y/n)"),
            "answered prompt still in region: {region:?}"
        );
        assert_eq!(
            status_of(Duration::from_millis(50), &region, ""),
            Status::Working
        );
    }

    #[test]
    fn multi_line_prompt_box_is_detected() {
        let tail = "Edited src/main.rs\n╭────────────────────────╮\n│ Do you want to proceed? │\n\
                    │  ❯ 1. Yes              │\n│    2. No               │\n╰────────────────────────╯\n"
            .as_bytes();
        let region = prompt_region(tail);
        assert_eq!(
            status_of(Duration::from_millis(50), &region, ""),
            Status::Blocked
        );
    }

    #[test]
    fn old_prose_far_back_in_tail_is_not_blocked() {
        let mut tail = String::from("I'll ask whether to continue? later on\n");
        for i in 0..10 {
            tail.push_str(&format!("step {i} complete\n"));
        }
        let region = prompt_region(tail.as_bytes());
        assert_eq!(
            status_of(Duration::from_millis(50), &region, ""),
            Status::Working
        );
    }

    #[test]
    fn disappearing_agent_yields_one_done_entry_then_expires() {
        let now = SystemTime::now();
        let mut done: HashMap<SessionId, (AgentInfo, SystemTime)> = HashMap::new();

        let prev = live_map(&[1]);
        let live = live_map(&[1]);
        reconcile_done(&prev, &live, &mut done, now, 1000);
        assert!(done.is_empty());

        let prev = live_map(&[1]);
        let live: HashMap<SessionId, AgentInfo> = HashMap::new();
        reconcile_done(&prev, &live, &mut done, now, 2000);
        assert_eq!(done.len(), 1);
        let (row, _) = &done[&1];
        assert_eq!(row.status, Status::Done);
        assert_eq!(row.status_since_ms, 2000);
        assert_eq!(row.name, "claude");

        let prev: HashMap<SessionId, AgentInfo> = HashMap::new();
        reconcile_done(&prev, &live, &mut done, now, 3000);
        assert_eq!(done.len(), 1);
        assert_eq!(done[&1].0.status_since_ms, 2000);

        let later = now + DONE_LINGER + Duration::from_secs(1);
        reconcile_done(&prev, &live, &mut done, later, 9000);
        assert!(done.is_empty());
    }

    #[test]
    fn returning_agent_clears_its_done_entry() {
        let now = SystemTime::now();
        let mut done: HashMap<SessionId, (AgentInfo, SystemTime)> = HashMap::new();
        reconcile_done(&live_map(&[1]), &HashMap::new(), &mut done, now, 1000);
        assert_eq!(done.len(), 1);
        reconcile_done(&HashMap::new(), &live_map(&[1]), &mut done, now, 2000);
        assert!(done.is_empty());
    }

    #[test]
    fn osc_title_extracts_last_complete_title() {
        assert_eq!(osc_title(b"\x1b]2;building nib\x07rest"), "building nib");
        assert_eq!(osc_title(b"\x1b]0;packaging\x1b\\x"), "packaging");
        assert_eq!(osc_title(b"\x1b]2;first\x07\x1b]2;second\x07"), "second");
        assert_eq!(osc_title(b"just output\n"), "");
        assert_eq!(osc_title(b"\x1b]7;file:///tmp\x07"), "");
    }

    #[test]
    fn spinner_in_osc_title_reads_working_when_buffer_is_silent() {
        let tail = "\x1b]2;⠹ building\x07(quiet buffer)\n".as_bytes();
        let quiet = WORKING_WINDOW + Duration::from_secs(30);
        assert_eq!(
            status_of(quiet, &prompt_region(tail), &osc_title(tail)),
            Status::Working,
        );
        let idle = b"\x1b]2;my-project\x07> \n";
        assert_eq!(
            status_of(quiet, &prompt_region(idle), &osc_title(idle)),
            Status::Idle,
        );
    }

    #[test]
    fn working_to_idle_is_held_one_poll_then_released() {
        let mut p = 0u8;
        assert_eq!(
            debounce_idle(Some(Status::Working), Status::Idle, &mut p),
            Status::Working
        );
        assert_eq!(
            debounce_idle(Some(Status::Working), Status::Idle, &mut p),
            Status::Idle
        );

        let mut p = 0u8;
        debounce_idle(Some(Status::Working), Status::Idle, &mut p);
        assert_eq!(
            debounce_idle(Some(Status::Working), Status::Working, &mut p),
            Status::Working
        );
        assert_eq!(p, 0);

        let mut p = 0u8;
        assert_eq!(
            debounce_idle(Some(Status::Idle), Status::Idle, &mut p),
            Status::Idle
        );
        assert_eq!(
            debounce_idle(Some(Status::Working), Status::Blocked, &mut p),
            Status::Blocked
        );
    }
}
