//! Git state for the UI: branch, ahead/behind, and per-file working-tree status (explorer
//! decorations + changes panel), plus a per-file line diff (editor gutter). Shells out to
//! `git` rather than linking a git library — the app already assumes a real shell environment.

use serde::Serialize;
use std::path::Path;
use std::process::Command;

/// Expand a leading `~` to `$HOME`. Mirrors `fs::expand_path` but kept local so this module
/// doesn't couple to the filesystem commands. Non-`~` paths pass through unchanged.
fn expand_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "~" || trimmed.is_empty() {
        return home_dir().unwrap_or_else(|| trimmed.to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = home_dir() {
            return format!("{home}/{rest}");
        }
    }
    trimmed.to_string()
}

fn home_dir() -> Option<String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
}

/// One changed path. `x`/`y` are the porcelain index/worktree status codes (e.g. 'M', 'A',
/// 'D', 'R', '?'); the frontend maps them to a colour + badge.
#[derive(Serialize)]
pub struct GitFile {
    /// Absolute path (repo root + rel), for matching against explorer entries.
    path: String,
    /// Path relative to the repo root, for display in the changes panel.
    rel: String,
    /// Index (staged) status code, ' ' if none.
    x: String,
    /// Worktree (unstaged) status code, ' ' if none.
    y: String,
}

#[derive(Serialize, Default)]
pub struct GitStatus {
    /// Current branch, or None when detached / not a repo / no commits yet.
    branch: Option<String>,
    detached: bool,
    ahead: u32,
    behind: u32,
    /// Repo root (absolute), or None if `path` isn't inside a work tree.
    root: Option<String>,
    files: Vec<GitFile>,
}

fn run(dir: &str, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

/// Parse `git status --porcelain=v1 -b -z` output into a GitStatus (branch header + entries).
/// Pure so it's unit-testable without a repo. `root` is used to build absolute file paths.
fn parse_porcelain(stdout: &str, root: &str) -> GitStatus {
    let mut st = GitStatus::default();
    let mut fields = stdout.split('\0');
    while let Some(entry) = fields.next() {
        if entry.is_empty() {
            continue;
        }
        if let Some(hdr) = entry.strip_prefix("## ") {
            parse_branch_header(hdr, &mut st);
            continue;
        }
        // "XY path" — codes at 0,1; a space at 2; the path from 3 on.
        if entry.len() < 4 {
            continue;
        }
        let x = &entry[0..1];
        let y = &entry[1..2];
        let rel = entry[3..].to_string();
        // Rename/copy entries carry the ORIGINAL path in the next NUL field — consume it.
        if x == "R" || x == "C" || y == "R" || y == "C" {
            let _ = fields.next();
        }
        st.files.push(GitFile {
            path: format!("{}/{}", root.trim_end_matches('/'), rel),
            rel,
            x: x.to_string(),
            y: y.to_string(),
        });
    }
    st
}

/// Parse the `## ...` branch header: name, and any `[ahead N, behind M]`.
fn parse_branch_header(hdr: &str, st: &mut GitStatus) {
    if hdr.starts_with("HEAD (no branch)") || hdr.starts_with('(') {
        st.detached = true;
        return;
    }
    if let Some(rest) = hdr.strip_prefix("No commits yet on ") {
        st.branch = rest.split_whitespace().next().map(str::to_string);
        return;
    }
    let name = hdr
        .split("...")
        .next()
        .unwrap_or(hdr)
        .split_whitespace()
        .next()
        .unwrap_or("");
    if !name.is_empty() {
        st.branch = Some(name.to_string());
    }
    if let Some((_, bracket)) = hdr.split_once('[') {
        for part in bracket.trim_end_matches(']').split(',') {
            let part = part.trim();
            if let Some(n) = part.strip_prefix("ahead ") {
                st.ahead = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = part.strip_prefix("behind ") {
                st.behind = n.trim().parse().unwrap_or(0);
            }
        }
    }
}

/// Branch + ahead/behind + changed files for `path`. Empty (branch None) if not a repo.
// ponytail: two `git` subprocesses per call. Fine at UI poll rates (the caller gates the
// poll on cwd change); filenames-with-newlines aren't handled (-z splits on NUL, but git
// still can't disambiguate a literal NUL — vanishingly rare, not worth the complexity).
#[tauri::command(async)]
pub fn git_status(path: String) -> GitStatus {
    let dir = expand_path(&path);
    let Some(root) = run(&dir, &["rev-parse", "--show-toplevel"]) else {
        return GitStatus::default();
    };
    let root = root.trim().to_string();
    let Some(out) =
        run(&dir, &["status", "--porcelain=v1", "-b", "-z", "--untracked-files=all"])
    else {
        return GitStatus { root: Some(root), ..Default::default() };
    };
    let mut st = parse_porcelain(&out, &root);
    st.root = Some(root);
    st
}

/// One changed line in the editor gutter. `kind` is "add" | "mod" | "del".
#[derive(Serialize)]
pub struct DiffLine {
    line: u32,
    kind: &'static str,
}

/// Parse unified-diff (`-U0`) hunk headers into per-line change markers for the NEW file.
fn parse_diff(stdout: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        if !line.starts_with("@@") {
            continue;
        }
        // @@ -oldStart,oldCount +newStart,newCount @@
        let Some(minus) = line.split('-').nth(1).and_then(|s| s.split('+').next()) else {
            continue;
        };
        let old_count: u32 = minus
            .trim()
            .split(',')
            .nth(1)
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(1);
        let Some(plus) = line.split('+').nth(1).and_then(|s| s.split('@').next()) else {
            continue;
        };
        let mut it = plus.trim().split(',');
        let start: u32 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let new_count: u32 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(1);
        if new_count == 0 {
            // Pure deletion — mark the surviving line just after the removed block.
            out.push(DiffLine { line: start.max(1), kind: "del" });
        } else {
            let kind = if old_count == 0 { "add" } else { "mod" };
            for l in start..start + new_count {
                out.push(DiffLine { line: l, kind });
            }
        }
    }
    out
}

/// Per-line git diff of a single file vs HEAD, for the editor's change gutter. Empty if the
/// file is untracked, unchanged, or not in a repo.
#[tauri::command(async)]
pub fn git_file_diff(path: String) -> Vec<DiffLine> {
    let file = expand_path(&path);
    // `git -C` takes a directory: run from the file's parent and pass the file as a pathspec.
    // (Handing `-C` the file itself makes git fatal, which silently yielded an empty gutter.)
    let Some(dir) = Path::new(&file).parent().and_then(|p| p.to_str()) else {
        return Vec::new();
    };
    let Some(out) = run(
        dir,
        &["--no-pager", "diff", "--no-color", "-U0", "HEAD", "--", &file],
    ) else {
        return Vec::new();
    };
    parse_diff(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// End-to-end against a real repo: `git_file_diff` used to hand `git -C` the *file* path,
    /// which fatals ("Not a directory"), so it returned an empty Vec on every call and the
    /// editor gutter was dead. Nothing caught that because nothing ever ran it against git —
    /// so this drives the real binary, and `parse_diff` finally sees real hunk headers.
    #[test]
    fn file_diff_marks_changed_lines_in_a_real_repo() {
        let dir = std::env::temp_dir().join(format!("nib-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_str().unwrap();

        let git = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(d)
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?} failed");
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t"]);
        git(&["config", "user.name", "t"]);

        let file = dir.join("a.txt");
        std::fs::write(&file, "one\ntwo\nthree\n").unwrap();
        git(&["add", "a.txt"]);
        git(&["commit", "-qm", "init"]);

        // Unchanged: no markers.
        let path = file.to_str().unwrap().to_string();
        assert!(git_file_diff(path.clone()).is_empty());

        // Modify line 2 → exactly one "mod" marker on line 2.
        std::fs::write(&file, "one\nTWO\nthree\n").unwrap();
        let diff = git_file_diff(path);
        assert_eq!(diff.len(), 1, "expected one changed line, got {}", diff.len());
        assert_eq!((diff[0].line, diff[0].kind), (2, "mod"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_branch_ahead_behind() {
        let mut st = GitStatus::default();
        parse_branch_header("main...origin/main [ahead 2, behind 1]", &mut st);
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!((st.ahead, st.behind), (2, 1));
    }

    #[test]
    fn parses_plain_and_initial_and_detached_branches() {
        let mut a = GitStatus::default();
        parse_branch_header("feature/x", &mut a);
        assert_eq!(a.branch.as_deref(), Some("feature/x"));

        let mut b = GitStatus::default();
        parse_branch_header("No commits yet on main", &mut b);
        assert_eq!(b.branch.as_deref(), Some("main"));

        let mut c = GitStatus::default();
        parse_branch_header("HEAD (no branch)", &mut c);
        assert!(c.detached && c.branch.is_none());
    }

    #[test]
    fn parses_porcelain_entries_with_rename() {
        // modified (staged), untracked, and a rename (orig path in the next field).
        let raw = "## main\0M  src/a.rs\0?? new.txt\0R  dst.rs\0src.rs\0";
        let st = parse_porcelain(raw, "/repo");
        assert_eq!(st.files.len(), 3);
        assert_eq!(st.files[0].path, "/repo/src/a.rs");
        assert_eq!((st.files[0].x.as_str(), st.files[0].y.as_str()), ("M", " "));
        assert_eq!(st.files[1].x.as_str(), "?");
        assert_eq!(st.files[2].rel, "dst.rs");
    }

    #[test]
    fn parses_diff_hunks_into_line_kinds() {
        // one added line (old count 0), one modified block, one deletion.
        let diff = "@@ -0,0 +5 @@\n@@ -10,2 +10,2 @@\n@@ -20,1 +19,0 @@\n";
        let d = parse_diff(diff);
        assert_eq!(d[0].line, 5);
        assert_eq!(d[0].kind, "add");
        assert!(d.iter().any(|l| l.kind == "mod" && l.line == 10));
        assert!(d.iter().any(|l| l.kind == "mod" && l.line == 11));
        assert!(d.iter().any(|l| l.kind == "del" && l.line == 19));
    }
}
