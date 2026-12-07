use serde::Serialize;
use std::path::Path;
use std::process::Command;

#[derive(Serialize)]
pub struct GitFile {
    path: String,
    rel: String,
    x: String,
    y: String,
}

#[derive(Serialize, Default)]
pub struct GitStatus {
    branch: Option<String>,
    detached: bool,
    ahead: u32,
    behind: u32,
    root: Option<String>,
    files: Vec<GitFile>,
}

fn run(dir: &str, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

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
        if entry.len() < 4 {
            continue;
        }
        let x = &entry[0..1];
        let y = &entry[1..2];
        let rel = entry[3..].to_string();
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

#[tauri::command(async)]
pub fn git_status(path: String) -> GitStatus {
    let dir = crate::fs::expand_path(&path).unwrap_or(path);
    let Some(root) = run(&dir, &["rev-parse", "--show-toplevel"]) else {
        return GitStatus::default();
    };
    let root = root.trim().to_string();
    let Some(out) = run(
        &dir,
        &[
            "status",
            "--porcelain=v1",
            "-b",
            "-z",
            "--untracked-files=all",
        ],
    ) else {
        return GitStatus {
            root: Some(root),
            ..Default::default()
        };
    };
    let mut st = parse_porcelain(&out, &root);
    st.root = Some(root);
    st
}

#[derive(Serialize)]
pub struct DiffLine {
    line: u32,
    kind: &'static str,
}

fn parse_diff(stdout: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        if !line.starts_with("@@") {
            continue;
        }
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
            out.push(DiffLine {
                line: start.max(1),
                kind: "del",
            });
        } else {
            let kind = if old_count == 0 { "add" } else { "mod" };
            for l in start..start + new_count {
                out.push(DiffLine { line: l, kind });
            }
        }
    }
    out
}

#[tauri::command(async)]
pub fn git_file_diff(path: String) -> Vec<DiffLine> {
    let file = crate::fs::expand_path(&path).unwrap_or(path);
    let Some(dir) = Path::new(&file).parent().and_then(|p| p.to_str()) else {
        return Vec::new();
    };
    let Some(out) = run(
        dir,
        &[
            "--no-pager",
            "diff",
            "--no-ext-diff",
            "--no-color",
            "-U0",
            "HEAD",
            "--",
            &file,
        ],
    ) else {
        return Vec::new();
    };
    parse_diff(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let path = file.to_str().unwrap().to_string();
        assert!(git_file_diff(path.clone()).is_empty());

        std::fs::write(&file, "one\nTWO\nthree\n").unwrap();
        let diff = git_file_diff(path);
        assert_eq!(
            diff.len(),
            1,
            "expected one changed line, got {}",
            diff.len()
        );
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
        let diff = "@@ -0,0 +5 @@\n@@ -10,2 +10,2 @@\n@@ -20,1 +19,0 @@\n";
        let d = parse_diff(diff);
        assert_eq!(d[0].line, 5);
        assert_eq!(d[0].kind, "add");
        assert!(d.iter().any(|l| l.kind == "mod" && l.line == 10));
        assert!(d.iter().any(|l| l.kind == "mod" && l.line == 11));
        assert!(d.iter().any(|l| l.kind == "del" && l.line == 19));
    }
}
