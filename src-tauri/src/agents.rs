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

/// Fragments that mean the agent is BUSY and does not want you. Agents advertise this in their
/// footer while a turn is running ("esc to interrupt"), and a spinner frame is the same claim.
///
/// This exists because silence is not evidence of idleness. An agent waiting on a slow API call
/// prints nothing for many seconds, and quiet-time alone would call that "idle — your move".
/// There is no OS-level fix: an event-loop CLI parked in `kevent` awaiting your keypress and one
/// awaiting a socket are in the *same syscall*, and macOS exposes no wchan to tell them apart.
/// So we believe the agent's own claim about itself over an inference from silence.
///
/// Erring toward Working is the safe direction: a false Working merely delays a nudge, while a
/// false Idle is an interruption for an agent that never wanted you.
const WORK_PATTERNS: &[&str] = &[
    "esc to interrupt", "esc to cancel", "ctrl+c to cancel", "ctrl-c to cancel",
    "esc to stop", "thinking", "generating", "working…", "working...",
];

/// Braille/line spinner frames — an animating spinner means a turn is in flight.
const SPINNER_FRAMES: &[char] = &[
    '⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏', '⣾', '⣽', '⣻', '⢿', '⡿', '⣟', '⣯', '⣷',
];

/// Poll interval. ponytail: fine for a handful of panes; drive it off PTY output activity
/// instead of a fixed timer if it ever feels laggy.
const POLL: Duration = Duration::from_millis(800);
/// Output seen more recently than this ⇒ the agent is actively working. Generous: this is the
/// fallback for agents that print no working indicator at all, and calling a thinking agent
/// "idle" costs more (a spurious nudge) than taking a few extra seconds to notice a real one.
const WORKING_WINDOW: Duration = Duration::from_secs(4);
/// How long a `done` row lingers in the panel after the agent exits before it's dropped.
/// A handful of poll cycles — long enough to notice, short enough to not clutter.
const DONE_LINGER: Duration = Duration::from_secs(5);
/// Consecutive idle polls required before a Working agent is allowed to flip to Idle. A one-poll
/// gap in the agent's working signal — a spinner frame that lands outside the tail window, a
/// title rewritten between frames — would otherwise flash the row to Idle and back. Holding one
/// extra ~800ms poll smooths that. herdr does the same with a 3-confirmation / 700ms window.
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

/// Upper bound on how far one cursor-motion escape may pad. Bounds the memory a single
/// (possibly hostile) escape sequence can allocate; far wider than any real prompt line.
const MAX_COL: usize = 4096;

/// Strip ANSI escape sequences (CSI/OSC and lone escapes) so prompt text can be matched as
/// plain text. Small hand-rolled scanner — enough for tail matching, not a full parser.
///
/// Horizontal cursor motion is rendered as spaces rather than dropped. A TUI agent lays its
/// footer out by *jumping to a column* (`CSI n G`) instead of printing padding — a real capture
/// of Claude Code has 147 column-jumps and 32 cursor-forwards in 8 seconds. Discarding them
/// welds the words together, which is why the panel read "Entertoconfirm·Esctocancel".
fn strip_ansi(bytes: &[u8]) -> String {
    let bytes = drop_leading_orphan_csi(bytes);
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    // Column of the next character on the current line, so a jump knows how far to pad.
    // Counted in chars (UTF-8 lead bytes), so a multi-byte glyph is one column.
    let mut col: usize = 0;
    let pad_to = |out: &mut Vec<u8>, col: &mut usize, target: usize| {
        // Clamp the jump. This runs on untrusted PTY output every monitor poll, so a hostile
        // `\x1b[999999999G` would otherwise pad ~1GB of spaces and OOM the app. No real prompt
        // line is anywhere near MAX_COL columns wide.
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
                    // CSI: params/intermediates until a final byte 0x40..=0x7e.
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
                        // CHA / HPA — jump to an absolute column (1-based). Pad out to it.
                        // A leftward jump can't be un-written, so it's ignored.
                        Some(b'G') | Some(b'`') => {
                            let target = n.unwrap_or(1).saturating_sub(1);
                            pad_to(&mut out, &mut col, target);
                        }
                        // CUF — move right n columns (default 1). saturating_add so a huge n
                        // can't overflow usize (pad_to then clamps the result to MAX_COL).
                        Some(b'C') => {
                            let target = col.saturating_add(n.unwrap_or(1));
                            pad_to(&mut out, &mut col, target);
                        }
                        // CUP — absolute row;col. A full-screen TUI draws with these and emits
                        // no newlines at all (a real capture of Claude Code has ZERO), so
                        // without this the whole screen welds into one line and there is no
                        // "last line" to show. Treat a row move as a line break.
                        // ponytail: an approximation, not a screen buffer — good enough to pick
                        // the last line and the prompt region, which is all this is used for.
                        Some(b'H') | Some(b'f') => {
                            out.push(b'\n');
                            col = 0;
                            let target = params.get(1).copied().flatten().unwrap_or(1);
                            pad_to(&mut out, &mut col, target.saturating_sub(1));
                        }
                        _ => {}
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
        } else if bytes[i] == b'\r' {
            // A screen-drawing TUI emits no newlines (the capture has zero) — it returns to
            // column 0 with CR and positions with CUP. Rust's `str::lines()` splits only on
            // '\n', so a bare CR left the whole screen welded into a single line with no
            // meaningful "last line" to show. Treat it as a line break.
            out.push(b'\n');
            col = 0;
            i += 1;
        } else {
            if bytes[i] == b'\n' {
                col = 0;
            } else if bytes[i] & 0xc0 != 0x80 {
                col += 1; // UTF-8 lead byte ⇒ one more column (continuations don't count)
            }
            out.push(bytes[i]);
            i += 1;
        }
    }
    // Decode as UTF-8, not byte-as-char: `b as char` is Latin-1, so every multi-byte glyph an
    // agent draws (box-drawing, ❯, ✓, emoji) came out as mojibake in the panel. Lossy because a
    // tail window can begin mid-codepoint — that's one replacement char, not a garbled line.
    String::from_utf8_lossy(&out).into_owned()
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

/// How many trailing non-empty lines count as "the prompt region" for block detection.
/// A confirmation prompt is the *last thing on screen*, but agents draw it as a box spanning
/// several lines (border, question, options, border), so the last line alone isn't enough.
const PROMPT_LINES: usize = 6;

/// The last few non-empty lines of the tail, ANSI-stripped and lower-cased — where a prompt
/// actually lives. Block detection must NOT scan the whole tail: once you answered a `(y/n)`,
/// that text lingers in the tail for hundreds more bytes, and matching it there pins the agent
/// to `Blocked` while it is busily working. Scoping to the trailing lines means new output
/// pushes an answered prompt out of the window immediately, which is exactly the semantics
/// wanted — "is a prompt on screen right now", not "was one ever printed".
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

/// The most recent window-title string the agent set via OSC (`ESC ] 0|1|2 ; <text> BEL/ST`).
/// `strip_ansi` discards OSC, but agents like Claude Code advertise a running turn by animating
/// a spinner in the *title* while the visible buffer shows nothing — so the title is a
/// high-signal "working" input we'd otherwise throw away. Returns the last complete title in the
/// tail (empty if none). A tail window can begin mid-sequence; a decapitated leading OSC simply
/// isn't matched, and the next complete one wins.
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
            // Title-setting OSC codes are 0 (icon+title), 1 (icon), 2 (title).
            if matches!(&tail[ps_start..j], b"0" | b"1" | b"2") && tail.get(j) == Some(&b';') {
                let text_start = j + 1;
                let mut k = text_start;
                while k < tail.len() && tail[k] != 0x07 {
                    if tail[k] == 0x1b && tail.get(k + 1) == Some(&b'\\') {
                        break; // ST terminator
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

/// Derive an agent's status from its quiet time and the prompt region (see `prompt_region`).
///
/// Precedence, strongest evidence first:
///   1. Blocked — a confirmation prompt is on screen. Beats everything, including recent
///      output: the prompt itself *is* recent output, but the agent is waiting on you.
///   2. Working — the agent says so ("esc to interrupt", a spinner in the footer OR the window
///      title). Beats quiet time, which is the whole point: a silent agent thinking for 30s is
///      working, not idle.
///   3. Working — it printed something lately.
///   4. Idle — quiet, and claiming nothing. Its turn is done; your move.
fn status_of(quiet: Duration, region: &str, title: &str) -> Status {
    if BLOCK_PATTERNS.iter().any(|p| region.contains(p)) {
        Status::Blocked
    } else if says_working(region, title) || quiet < WORKING_WINDOW {
        Status::Working
    } else {
        Status::Idle
    }
}

/// Does the agent's own UI claim a turn is in flight — in the visible footer or the OSC title?
fn says_working(region: &str, title: &str) -> bool {
    let claims = |s: &str| {
        WORK_PATTERNS.iter().any(|p| s.contains(p)) || s.chars().any(|c| SPINNER_FRAMES.contains(&c))
    };
    claims(region) || claims(&title.to_lowercase())
}

/// Hold a Working→Idle transition until the idle read persists (see IDLE_HOLD_POLLS). `pending`
/// is the per-session count of consecutive held polls; returns the status to actually publish.
/// Only a Working→Idle flip is damped — Blocked, or a return to Working, publishes at once and
/// resets the counter.
fn debounce_idle(prev: Option<Status>, raw: Status, pending: &mut u8) -> Status {
    if raw == Status::Idle && prev == Some(Status::Working) && *pending < IDLE_HOLD_POLLS {
        *pending += 1;
        return Status::Working;
    }
    *pending = 0;
    raw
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
        // Per-session count of consecutive idle polls held back from a Working row (IDLE_HOLD_POLLS).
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
                // Damp a Working→Idle flip so a one-poll signal gap doesn't flash the row.
                let prev = status_since.get(&p.id).map(|(s, _)| *s);
                let status = debounce_idle(prev, raw, idle_pending.entry(p.id).or_insert(0));
                // Reuse the stored start time only while the status is unchanged.
                let since = match status_since.get(&p.id) {
                    Some((prev, ms)) if *prev == status => *ms,
                    _ => now_ms,
                };
                live.insert(p.id, AgentInfo {
                    session_id: p.id,
                    name: name.to_string(),
                    status,
                    cwd: p.cwd.clone(),
                    last_line: last_output_line(&p.tail),
                    status_since_ms: since,
                });
            }
            // Forget debounce counters for sessions that are no longer live agents.
            idle_pending.retain(|id, _| live.contains_key(id));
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
        debounce_idle, osc_title, prompt_region,
        agent_for, last_output_line, reconcile_done, status_of, strip_ansi, AgentInfo, Status,
        DONE_LINGER, MAX_COL, WORKING_WINDOW,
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
        assert_eq!(status_of(Duration::from_millis(100), "generating...", ""), Status::Working);
    }

    #[test]
    fn status_idle_when_quiet_at_prompt() {
        assert_eq!(status_of(WORKING_WINDOW + Duration::from_secs(1), "$ ", ""), Status::Idle);
    }

    #[test]
    fn status_blocked_beats_recent_output() {
        // A y/n prompt just printed (recent) is blocked, not working.
        assert_eq!(status_of(Duration::from_millis(50), "continue? (y/n)", ""), Status::Blocked);
        assert_eq!(status_of(Duration::from_secs(9), "overwrite?", ""), Status::Blocked);
    }

    #[test]
    fn column_jumps_become_spaces_not_welded_words() {
        // Agents lay out a footer by jumping to a column (CSI n G) rather than printing padding.
        // Dropping those sequences produced "Entertoconfirm·Esctocancel" in the panel.
        let raw = b"\x1b[1GEnter\x1b[7Gto\x1b[10Gconfirm\x1b[18G\xc2\xb7\x1b[20GEsc\x1b[24Gto\x1b[27Gcancel";
        let out = strip_ansi(raw);
        assert_eq!(out, "Enter to confirm · Esc to cancel");
        assert_eq!(last_output_line(raw), "Enter to confirm · Esc to cancel");
    }

    #[test]
    fn oversized_column_jump_is_clamped_not_gigabytes() {
        // A hostile `\x1b[999999999G` in PTY output must not pad ~1GB of spaces and OOM the
        // app (this runs on every monitor poll). Clamp to MAX_COL. Same for CUF overflow.
        assert!(strip_ansi(b"\x1b[999999999GX").len() <= MAX_COL + 2);
        assert!(strip_ansi(b"a\x1b[18446744073709551615CX").len() <= MAX_COL + 2);
        // CUP row;col with an absurd column is clamped too.
        assert!(strip_ansi(b"\x1b[1;999999999HX").len() <= MAX_COL + 3);
    }

    #[test]
    fn cursor_forward_becomes_spaces() {
        // CUF (CSI n C) is the other way agents space things out; default param is 1.
        assert_eq!(strip_ansi(b"a\x1b[3Cb"), "a   b");
        assert_eq!(strip_ansi(b"a\x1b[Cb"), "a b");
    }

    #[test]
    fn column_tracking_survives_colour_and_newlines() {
        // Colour codes must not advance the column, and a newline resets it.
        // "ok" fills columns 1-2, so a jump to column 6 pads columns 3,4,5 — three spaces.
        assert_eq!(strip_ansi(b"\x1b[32mok\x1b[0m\x1b[6Gnext"), "ok   next");
        assert_eq!(strip_ansi(b"one\nx\x1b[4Gy"), "one\nx  y");
        // A leftward jump can't be un-written — it must not corrupt the line.
        assert_eq!(strip_ansi(b"abcdef\x1b[2Gz"), "abcdefz");
    }

    #[test]
    fn silent_thinking_agent_is_working_not_idle() {
        // THE false-idle bug: an agent waiting on a slow API prints nothing, and quiet-time
        // alone would call that "idle — your move" and (with notifications on) page you for an
        // agent that never wanted you. Its own footer says otherwise; believe the footer.
        let quiet = WORKING_WINDOW + Duration::from_secs(60);
        let region = prompt_region("✻ Cogitating… (47s · esc to interrupt)".as_bytes());
        assert_eq!(status_of(quiet, &region, ""), Status::Working);

        // A spinner frame is the same claim.
        let region = prompt_region("⠹ Running tests".as_bytes());
        assert_eq!(status_of(quiet, &region, ""), Status::Working);
    }

    #[test]
    fn quiet_agent_claiming_nothing_is_idle() {
        // The genuine "your move" case: turn finished, input prompt showing, no work claimed.
        let region = prompt_region("│ > Try \"fix the lint errors\"".as_bytes());
        assert_eq!(status_of(WORKING_WINDOW + Duration::from_secs(1), &region, ""), Status::Idle);
    }

    #[test]
    fn blocked_beats_a_working_claim() {
        // A confirmation prompt can be on screen while the footer still says "esc to interrupt".
        // Waiting on you outranks any claim of busyness.
        let region = prompt_region(
            "│ Do you want to proceed? │\n│ ❯ 1. Yes │\n(esc to interrupt)".as_bytes(),
        );
        assert_eq!(status_of(Duration::from_millis(10), &region, ""), Status::Blocked);
    }

    #[test]
    fn strip_ansi_preserves_utf8() {
        // Was `bytes[i] as char` (Latin-1), which turned every box-drawing glyph an agent
        // prints into mojibake ("â•­â”€") in the panel.
        let raw = "╭─ Continue? ─╮ ✓ ❯".as_bytes();
        assert_eq!(strip_ansi(raw), "╭─ Continue? ─╮ ✓ ❯");
        // Coloured, and with a codepoint chopped by the tail boundary → one replacement char,
        // not a garbled line.
        assert_eq!(strip_ansi(b"\x1b[32m\xe2\x9c\x93 ok\x1b[0m"), "✓ ok");
    }

    #[test]
    fn answered_prompt_does_not_stay_blocked() {
        // THE bug: block matching used to scan the whole tail, so an already-answered "(y/n)"
        // kept the agent pinned to Blocked while it was working. Scoped to the trailing lines,
        // subsequent output pushes it out of the window.
        let tail = b"Continue? (y/n)\ny\nReading files\nEditing src/main.rs\nRunning tests\n\
                     All tests passed\nWriting summary\nDone with step 1\n";
        let region = prompt_region(tail);
        assert!(!region.contains("(y/n)"), "answered prompt still in region: {region:?}");
        assert_eq!(status_of(Duration::from_millis(50), &region, ""), Status::Working);
    }

    #[test]
    fn multi_line_prompt_box_is_detected() {
        // Agents draw prompts as boxes — the last *line* is the bottom border, so last-line-only
        // matching would miss it. The trailing-lines window catches it.
        let tail = "Edited src/main.rs\n╭────────────────────────╮\n│ Do you want to proceed? │\n\
                    │  ❯ 1. Yes              │\n│    2. No               │\n╰────────────────────────╯\n"
            .as_bytes();
        let region = prompt_region(tail);
        assert_eq!(status_of(Duration::from_millis(50), &region, ""), Status::Blocked);
    }

    #[test]
    fn old_prose_far_back_in_tail_is_not_blocked() {
        // Prose mentioning a trigger word early in the tail must not block once it has scrolled
        // out of the prompt region.
        let mut tail = String::from("I'll ask whether to continue? later on\n");
        for i in 0..10 {
            tail.push_str(&format!("step {i} complete\n"));
        }
        let region = prompt_region(tail.as_bytes());
        assert_eq!(status_of(Duration::from_millis(50), &region, ""), Status::Working);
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

    #[test]
    fn osc_title_extracts_last_complete_title() {
        // OSC 2 (title) terminated by BEL.
        assert_eq!(osc_title(b"\x1b]2;building nib\x07rest"), "building nib");
        // OSC 0 (icon+title) terminated by ST (ESC \).
        assert_eq!(osc_title(b"\x1b]0;packaging\x1b\\x"), "packaging");
        // Last one wins when several are set.
        assert_eq!(osc_title(b"\x1b]2;first\x07\x1b]2;second\x07"), "second");
        // No title in the tail.
        assert_eq!(osc_title(b"just output\n"), "");
        // OSC 7 (cwd) is not a title code, so it's ignored.
        assert_eq!(osc_title(b"\x1b]7;file:///tmp\x07"), "");
    }

    #[test]
    fn spinner_in_osc_title_reads_working_when_buffer_is_silent() {
        // Claude animates a braille spinner in the WINDOW TITLE while a turn runs; the visible
        // buffer can show nothing at all. strip_ansi discards the title, so without reading it
        // this long-quiet agent would be called Idle and page you mid-turn.
        let tail = "\x1b]2;⠹ building\x07(quiet buffer)\n".as_bytes();
        let quiet = WORKING_WINDOW + Duration::from_secs(30);
        assert_eq!(
            status_of(quiet, &prompt_region(tail), &osc_title(tail)),
            Status::Working,
        );
        // Genuinely idle: quiet, plain prompt, no spinner anywhere → Idle.
        let idle = b"\x1b]2;my-project\x07> \n";
        assert_eq!(
            status_of(quiet, &prompt_region(idle), &osc_title(idle)),
            Status::Idle,
        );
    }

    #[test]
    fn working_to_idle_is_held_one_poll_then_released() {
        let mut p = 0u8;
        // First idle read after Working is held back as Working (a possible signal blip)...
        assert_eq!(debounce_idle(Some(Status::Working), Status::Idle, &mut p), Status::Working);
        // ...the next consecutive idle read is published as Idle.
        assert_eq!(debounce_idle(Some(Status::Working), Status::Idle, &mut p), Status::Idle);

        // A return to Working during the hold resets the counter (no lingering debt).
        let mut p = 0u8;
        debounce_idle(Some(Status::Working), Status::Idle, &mut p); // held, p = 1
        assert_eq!(debounce_idle(Some(Status::Working), Status::Working, &mut p), Status::Working);
        assert_eq!(p, 0);

        // Already-idle stays idle (nothing to damp), and Blocked is never held.
        let mut p = 0u8;
        assert_eq!(debounce_idle(Some(Status::Idle), Status::Idle, &mut p), Status::Idle);
        assert_eq!(debounce_idle(Some(Status::Working), Status::Blocked, &mut p), Status::Blocked);
    }
}
