//! OSC 7 scanner: shells announce their working directory with
//! `ESC ] 7 ; file://host/path ST`. We watch the PTY byte stream for it so tabs can be
//! reopened in the same cwd. Stateful because a sequence can split across reads.
//!
//! Best-effort: only shells configured to emit OSC 7 populate this; otherwise cwd stays
//! unknown and the tab reopens in $HOME.

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const OSC_MAX: usize = 4096;

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Ground,
    Esc,
    Osc,
    OscEsc,
}

#[derive(Default)]
pub struct Osc7Scanner {
    state: State,
    buf: Vec<u8>,
}

impl Osc7Scanner {
    /// Feed raw PTY bytes; `emit` is called with each decoded absolute path.
    pub fn feed<F: FnMut(String)>(&mut self, input: &[u8], mut emit: F) {
        for &b in input {
            match self.state {
                State::Ground => {
                    if b == ESC {
                        self.state = State::Esc;
                    }
                }
                State::Esc => match b {
                    b']' => {
                        self.state = State::Osc;
                        self.buf.clear();
                    }
                    ESC => {}
                    _ => self.state = State::Ground,
                },
                State::Osc => match b {
                    BEL => self.finish(&mut emit),
                    ESC => self.state = State::OscEsc,
                    _ => {
                        if self.buf.len() < OSC_MAX {
                            self.buf.push(b);
                        } else {
                            self.reset();
                        }
                    }
                },
                State::OscEsc => match b {
                    b'\\' => self.finish(&mut emit),
                    ESC => {}
                    _ => self.reset(),
                },
            }
        }
    }

    fn finish<F: FnMut(String)>(&mut self, emit: &mut F) {
        if let Some(rest) = self.buf.strip_prefix(b"7;") {
            if let Some(path) = parse_file_uri(rest) {
                emit(path);
            }
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.state = State::Ground;
        self.buf.clear();
    }
}

/// `file://host/percent/encoded/path` → decoded absolute path.
fn parse_file_uri(bytes: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(bytes).ok()?;
    let after_scheme = s.strip_prefix("file://")?;
    // Skip the host component; the path starts at the next '/'.
    let slash = after_scheme.find('/')?;
    Some(percent_decode(&after_scheme[slash..]))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(input: &[u8]) -> Vec<String> {
        let mut s = Osc7Scanner::default();
        let mut out = Vec::new();
        s.feed(input, |p| out.push(p));
        out
    }

    #[test]
    fn extracts_path_bel_terminated() {
        assert_eq!(
            scan(b"\x1b]7;file://host/Users/me/proj\x07"),
            vec!["/Users/me/proj".to_string()]
        );
    }

    #[test]
    fn extracts_path_st_terminated_and_percent_decoded() {
        assert_eq!(
            scan(b"\x1b]7;file://h/a%20b/c\x1b\\"),
            vec!["/a b/c".to_string()]
        );
    }

    #[test]
    fn handles_sequence_split_across_feeds() {
        let mut s = Osc7Scanner::default();
        let mut out = Vec::new();
        s.feed(b"\x1b]7;file://host/Us", |p| out.push(p));
        s.feed(b"ers/me\x07", |p| out.push(p));
        assert_eq!(out, vec!["/Users/me".to_string()]);
    }

    #[test]
    fn ignores_other_osc_and_plain_output() {
        assert!(scan(b"\x1b]0;window title\x07hello world").is_empty());
    }
}
