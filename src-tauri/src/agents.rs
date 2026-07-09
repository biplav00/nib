//! Agent detection: which sessions are running a recognized AI-agent CLI, surfaced to the
//! UI as one consolidated list (the herdr-style "agents panel"). We own every PTY, so this
//! is pure observation — read each session's foreground process name, match a table, and
//! emit `agents-changed` whenever the set changes. Status heuristics come in a later slice.

use std::collections::HashMap;
use std::thread;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::pty::{Registry, SessionId};

/// Recognized agent CLIs, matched against the foreground process name (basename).
/// ponytail: table-driven — add a tool here when you start using it.
const AGENTS: &[&str] = &[
    "claude", "codex", "aider", "gemini", "cursor", "ollama", "goose", "opencode", "crush",
];

/// Confirmation-prompt fragments that mean an agent is waiting on a yes/no from you.
/// Matched (lower-cased) against the ANSI-stripped output tail. ponytail: fragile by nature
/// — table-driven so a tool changing its prompt is a one-line fix here.
const BLOCK_PATTERNS: &[&str] = &[
    "(y/n)", "[y/n]", "y/n]", "yes/no", "do you want to proceed", "do you want to continue",
    "continue?", "proceed?", "press enter to continue", "overwrite?", "(yes/no)",
];

/// Poll interval. ponytail: fine for a handful of panes; drive it off PTY output activity
/// instead of a fixed timer if it ever feels laggy.
const POLL: Duration = Duration::from_millis(800);
/// Output seen more recently than this ⇒ the agent is actively working.
const WORKING_WINDOW: Duration = Duration::from_millis(1500);
/// How long a `done` row lingers in the panel after the agent exits before it's dropped.
/// A handful of poll cycles — long enough to notice, short enough to not clutter.
const DONE_LINGER: Duration = Duration::from_secs(5);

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
    /// Working directory of the agent's pane (OSC-7 tracked; None until the shell reports
    /// one). The UI shows its basename to tell same-name agents apart.
    cwd: Option<String>,
    /// The agent's most recent non-empty output line, for the sidebar. ANSI-stripped and
    /// truncated to 80 chars. Changes as a working agent prints, which is a wanted re-emit.
    last_line: String,
    /// Unix-epoch millis marking when the CURRENT `status` began — lets the UI show a
    /// duration ("blocked for 0:12"). Stable between status changes.
    status_since_ms: u64,
}

/// Match a foreground process command against the agent table, returning the canonical name.
/// `ps -o comm=` gives one command token (path, no args): "-zsh", "/usr/local/bin/claude".
fn agent_for(comm: &str) -> Option<&'static str> {
    let base = comm.trim().trim_start_matches('-'); // login shells show as "-zsh"
    let base = base.rsplit('/').next().unwrap_or(base); // strip any leading path
    AGENTS.iter().copied().find(|a| base.eq_ignore_ascii_case(a))
}

/// A tail window can begin in the *middle* of an escape sequence — the boundary chops off the
/// leading `\x1b[` (and often some params), leaving an orphan like `;189;147;249m` that has no
/// ESC for strip_ansi to catch, so it renders as literal text. Drop a leading run of CSI
/// param bytes (requiring a `;`, to avoid eating real text like "12packages") ending in a CSI
/// final byte. ponytail: only handles the leading orphan — a boundary can only decapitate the
/// sequence at byte 0, so mid-buffer sequences still carry their ESC and are handled normally.
fn drop_leading_orphan_csi(bytes: &[u8]) -> &[u8] {
    if bytes.first() == Some(&0x1b) {
        return bytes; // intact sequence — leave it to strip_ansi
    }
    let mut i = 0;
    if bytes.first() == Some(&b'[') {
        i = 1; // ESC chopped but '[' survived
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

/// Strip ANSI escape sequences (CSI/OSC and lone escapes) so prompt text can be matched as
/// plain text. Small hand-rolled scanner — enough for tail matching, not a full parser.
fn strip_ansi(bytes: &[u8]) -> String {
    let bytes = drop_leading_orphan_csi(bytes);
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            i += 1;
            match bytes.get(i) {
                Some(b'[') => {
                    // CSI: params/intermediates until a final byte 0x40..=0x7e.
                    i += 1;
                    while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                        i += 1;
                    }
                    i += 1; // consume the final byte
                }
                Some(b']') => {
                    // OSC: until BEL or ST (ESC \).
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
                _ => i += 1, // lone ESC or other — skip the next byte
            }
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

/// The agent's most recent non-empty output line, for sidebar display. Strips ANSI, takes
/// the last line that is non-empty after trimming, and caps it at 80 chars (char-safe, so
/// we never slice mid-codepoint) with a trailing '…'. Empty string if the tail has none.
fn last_output_line(tail: &[u8]) -> String {
    let text = strip_ansi(tail);
    let Some(line) = text.lines().rev().find(|l| !l.trim().is_empty()) else {
        return String::new();
    };
    let line = line.trim();
    if line.chars().count() > 80 {
        let truncated: String = line.chars().take(80).collect();
        format!("{truncated}…")
    } else {
        line.to_string()
    }
}

/// Derive an agent's status from its quiet time and (already ANSI-stripped, lower-cased)
/// output tail. Blocked wins over working: a fresh y/n prompt is recent output but the
/// agent is waiting on you, not busy.
fn status_of(quiet: Duration, tail_lower: &str) -> Status {
    if BLOCK_PATTERNS.iter().any(|p| tail_lower.contains(p)) {
        Status::Blocked
    } else if quiet < WORKING_WINDOW {
        Status::Working
    } else {
        Status::Idle
    }
}

/// Resolve pids → process command names via one `ps` call (cross-platform, no extra deps).
/// ponytail: one subprocess per poll; swap for libproc/procfs if it shows up in a profile.
fn comm_for_pids(pids: &[i32]) -> HashMap<i32, String> {
    let mut out = HashMap::new();
    if pids.is_empty() {
        return out;
    }
    let list = pids.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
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

/// Reconcile the lingering `done` set against this poll. Any session that had a recognized
/// agent last poll (`prev_live`) but has none now (`live`) — the agent exited or was replaced
/// by the shell — becomes a single `done` entry, stamped `now_ms` and set to drop at
/// `now + DONE_LINGER`. Entries are dropped once their deadline passes (so they're not
/// re-emitted forever) or if the agent comes back live in the same session. Mutates `done`.
fn reconcile_done(
    prev_live: &HashMap<SessionId, AgentInfo>,
    live: &HashMap<SessionId, AgentInfo>,
    done: &mut HashMap<SessionId, (AgentInfo, SystemTime)>,
    now: SystemTime,
    now_ms: u64,
) {
    // Expire lingered rows, and clear any row whose agent has returned to that session.
    done.retain(|id, (_, deadline)| *deadline > now && !live.contains_key(id));
    // Newly-exited agents (present last poll, gone now) get one `done` row each.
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

/// Spawn the detection loop. Emits `agents-changed` (`Vec<AgentInfo>`) on every change.
pub fn spawn_monitor(app: AppHandle) {
    thread::spawn(move || {
        let mut last: Vec<AgentInfo> = Vec::new();
        // Remembers when each still-present session's current status began, so the timer is
        // stable across polls and only resets when the status actually changes.
        let mut status_since: HashMap<SessionId, (Status, u64)> = HashMap::new();
        // Agents that were live on the previous poll, so we can spot one disappearing.
        let mut prev_live: HashMap<SessionId, AgentInfo> = HashMap::new();
        // Sessions whose agent just exited, kept briefly as `done` (value = row + drop deadline).
        let mut done: HashMap<SessionId, (AgentInfo, SystemTime)> = HashMap::new();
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
            let live: HashMap<SessionId, AgentInfo> = probes
                .iter()
                .filter_map(|p| {
                    let name = agent_for(comms.get(&p.fg_pid)?)?;
                    let tail = strip_ansi(&p.tail).to_lowercase();
                    let status = status_of(p.quiet, &tail);
                    // Reuse the stored start time only while the status is unchanged.
                    let since = match status_since.get(&p.id) {
                        Some((prev, ms)) if *prev == status => *ms,
                        _ => now_ms,
                    };
                    Some((
                        p.id,
                        AgentInfo {
                            session_id: p.id,
                            name: name.to_string(),
                            status,
                            cwd: p.cwd.clone(),
                            last_line: last_output_line(&p.tail),
                            status_since_ms: since,
                        },
                    ))
                })
                .collect();
            // Turn just-disappeared agents into lingering `done` rows and expire stale ones.
            reconcile_done(&prev_live, &live, &mut done, now, now_ms);
            // Rebuild the timer map to hold only live sessions, so exited sessions are
            // forgotten and a returning one restarts its timer.
            status_since = live
                .values()
                .map(|a| (a.session_id, (a.status, a.status_since_ms)))
                .collect();
            prev_live = live.clone();
            // Emit live agents plus any lingering `done` rows, in stable session order.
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
        agent_for, last_output_line, reconcile_done, status_of, strip_ansi, AgentInfo, Status,
        DONE_LINGER, WORKING_WINDOW,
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
            last_line: "thinking".to_string(),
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
        // colored "Continue? (y/n)" with a CSI color + reset
        let raw = b"\x1b[1;33mContinue? (y/n)\x1b[0m";
        assert_eq!(strip_ansi(raw), "Continue? (y/n)");
        // OSC title set (ESC ] 0 ; ... BEL) is dropped
        assert_eq!(strip_ansi(b"\x1b]0;title\x07done"), "done");
    }

    #[test]
    fn strips_decapitated_csi_at_tail_start() {
        // Window boundary chopped `\x1b[38;2` off a truecolor SGR, leaving an orphan fragment.
        assert_eq!(strip_ansi(b";189;147;249mOpus 4.8 (1M context)"), "Opus 4.8 (1M context)");
        // '[' survived but ESC didn't.
        assert_eq!(strip_ansi(b"[38;2;0;0;0mtext"), "text");
        // Real text starting with digits+letter (no ';') must NOT be eaten.
        assert_eq!(strip_ansi(b"12packages installed"), "12packages installed");
    }

    #[test]
    fn last_line_skips_trailing_blanks() {
        let raw = b"first line\nsecond line\n   \n\n";
        assert_eq!(last_output_line(raw), "second line");
        // Nothing but whitespace ⇒ empty.
        assert_eq!(last_output_line(b"\n   \n\n"), "");
        assert_eq!(last_output_line(b""), "");
    }

    #[test]
    fn last_line_truncates_long_line_with_ellipsis() {
        let raw = "x".repeat(200);
        let out = last_output_line(raw.as_bytes());
        assert_eq!(out.chars().count(), 81); // 80 chars + '…'
        assert!(out.ends_with('…'));
        assert_eq!(out, format!("{}…", "x".repeat(80)));
        // A line of exactly 80 chars is left untouched (no ellipsis).
        let exact = "y".repeat(80);
        assert_eq!(last_output_line(exact.as_bytes()), exact);
    }

    #[test]
    fn status_working_when_recent() {
        assert_eq!(status_of(Duration::from_millis(100), "generating..."), Status::Working);
    }

    #[test]
    fn status_idle_when_quiet_at_prompt() {
        assert_eq!(status_of(WORKING_WINDOW + Duration::from_secs(1), "$ "), Status::Idle);
    }

    #[test]
    fn status_blocked_beats_recent_output() {
        // A y/n prompt just printed (recent) is blocked, not working.
        assert_eq!(status_of(Duration::from_millis(50), "continue? (y/n)"), Status::Blocked);
        assert_eq!(status_of(Duration::from_secs(9), "overwrite?"), Status::Blocked);
    }

    #[test]
    fn disappearing_agent_yields_one_done_entry_then_expires() {
        let now = SystemTime::now();
        let mut done: HashMap<SessionId, (AgentInfo, SystemTime)> = HashMap::new();

        // Poll 1: session 1 has a live agent, nothing done yet.
        let prev = live_map(&[1]);
        let live = live_map(&[1]);
        reconcile_done(&prev, &live, &mut done, now, 1000);
        assert!(done.is_empty());

        // Poll 2: the agent has exited (session no longer live) → one `done` row appears.
        let prev = live_map(&[1]);
        let live: HashMap<SessionId, AgentInfo> = HashMap::new();
        reconcile_done(&prev, &live, &mut done, now, 2000);
        assert_eq!(done.len(), 1);
        let (row, _) = &done[&1];
        assert_eq!(row.status, Status::Done);
        assert_eq!(row.status_since_ms, 2000);
        assert_eq!(row.name, "claude");

        // Poll 3: still no live agent; the done row is NOT re-created (still exactly one,
        // same stamp) and is not re-emitted forever.
        let prev: HashMap<SessionId, AgentInfo> = HashMap::new();
        reconcile_done(&prev, &live, &mut done, now, 3000);
        assert_eq!(done.len(), 1);
        assert_eq!(done[&1].0.status_since_ms, 2000);

        // After the linger window: the row is dropped permanently.
        let later = now + DONE_LINGER + Duration::from_secs(1);
        reconcile_done(&prev, &live, &mut done, later, 9000);
        assert!(done.is_empty());
    }

    #[test]
    fn returning_agent_clears_its_done_entry() {
        let now = SystemTime::now();
        let mut done: HashMap<SessionId, (AgentInfo, SystemTime)> = HashMap::new();
        // Agent exits → done row.
        reconcile_done(&live_map(&[1]), &HashMap::new(), &mut done, now, 1000);
        assert_eq!(done.len(), 1);
        // Agent comes back live in the same session → the done row is cleared.
        reconcile_done(&HashMap::new(), &live_map(&[1]), &mut done, now, 2000);
        assert!(done.is_empty());
    }
}
