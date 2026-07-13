//! Filesystem commands for the file-explorer + editor feature: list a directory, read a
//! (text) file with sane caps, and write a file back. Reads tolerate odd entries rather
//! than hard-failing; the write is a plain overwrite.

use std::fs;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

/// Largest file we will read into memory for the viewer. Bigger files are read
/// up to this cap and flagged `truncated`.
const READ_CAP: usize = 1_000_000;
/// Window (from the start of the file) scanned for a NUL byte to flag binaries.
const BINARY_SNIFF: usize = 8192;

#[derive(Serialize)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

#[derive(Serialize)]
pub struct FileContent {
    pub content: String,
    pub truncated: bool,
    pub binary: bool,
}

/// Expand a leading `~` and treat an empty/whitespace-only path as home.
/// `"~"` → `$HOME`, `"~/dev"` → `$HOME/dev`. Non-`~` paths pass through unchanged.
fn expand_path(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "~" {
        return home_dir();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = home_dir()?;
        return Ok(Path::new(&home).join(rest).to_string_lossy().into_owned());
    }
    Ok(trimmed.to_string())
}

fn home_dir() -> Result<String, String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map_err(|_| "could not determine home directory".to_string())
}

/// Directories first, then files; within each group case-insensitive alphabetical.
fn sort_entries(entries: &mut [DirEntry]) {
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

#[tauri::command(async)]
pub fn list_dir(path: String) -> Result<Vec<DirEntry>, String> {
    let dir = expand_path(&path)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        // Skip names that aren't valid UTF-8; the frontend deals in Strings.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // Prefer the cheap file_type from the directory read; fall back to a
        // metadata call only when the OS didn't provide it.
        let is_dir = match entry.file_type() {
            Ok(ft) => ft.is_dir(),
            Err(_) => entry.metadata().map(|m| m.is_dir()).unwrap_or(false),
        };
        entries.push(DirEntry {
            name,
            path: entry.path().to_string_lossy().into_owned(),
            is_dir,
        });
    }
    sort_entries(&mut entries);
    Ok(entries)
}

#[tauri::command(async)]
pub fn read_file(path: String) -> Result<FileContent, String> {
    let file = expand_path(&path)?;
    let mut f = fs::File::open(&file).map_err(|e| e.to_string())?;

    // Read one byte past the cap so we can tell "exactly at cap" from "larger".
    let mut buf = Vec::new();
    let read = f
        .by_ref()
        .take(READ_CAP as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;

    let truncated = read > READ_CAP;
    if truncated {
        buf.truncate(READ_CAP);
    }

    if buf.iter().take(BINARY_SNIFF).any(|&b| b == 0) {
        return Ok(FileContent {
            content: String::new(),
            truncated: false,
            binary: true,
        });
    }

    Ok(FileContent {
        content: String::from_utf8_lossy(&buf).into_owned(),
        truncated,
        binary: false,
    })
}

/// Overwrite a file with `content` (the editor's save). Creates the file if missing;
/// does not create parent directories (you can only edit files that already have a home).
#[tauri::command(async)]
pub fn write_file(path: String, content: String) -> Result<(), String> {
    let file = expand_path(&path)?;
    fs::write(&file, content).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool) -> DirEntry {
        DirEntry {
            name: name.to_string(),
            path: format!("/x/{name}"),
            is_dir,
        }
    }

    #[test]
    fn sort_puts_dirs_first_then_case_insensitive_alpha() {
        let mut entries = vec![
            entry("Zebra.txt", false),
            entry("alpha", true),
            entry("beta.txt", false),
            entry("Bravo", true),
            entry("apple.txt", false),
        ];
        sort_entries(&mut entries);
        let order: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        // dirs first (alpha, Bravo), then files (apple, beta, Zebra) — all
        // ordered case-insensitively.
        assert_eq!(order, ["alpha", "Bravo", "apple.txt", "beta.txt", "Zebra.txt"]);
    }

    #[test]
    fn expand_bare_tilde_and_empty_go_home() {
        std::env::set_var("HOME", "/home/tester");
        assert_eq!(expand_path("~").unwrap(), "/home/tester");
        assert_eq!(expand_path("").unwrap(), "/home/tester");
        assert_eq!(expand_path("   ").unwrap(), "/home/tester");
        assert_eq!(expand_path("~/dev").unwrap(), "/home/tester/dev");
    }

    #[test]
    fn expand_passes_through_absolute_paths() {
        assert_eq!(expand_path("/etc/hosts").unwrap(), "/etc/hosts");
    }
}
