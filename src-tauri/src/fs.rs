//! Filesystem commands for the file-explorer + editor feature: list a directory, read a
//! (text) file with sane caps, and write a file back. Reads tolerate odd entries rather
//! than hard-failing; the write is a plain overwrite.

use std::fs;
use std::io::{Read, Write};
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
    // `&mut f` (not `f.by_ref()`): with both Read and Write in scope, `by_ref`
    // on a File is ambiguous between the two traits.
    let mut buf = Vec::new();
    let read = (&mut f)
        .take(READ_CAP as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;

    let truncated = read > READ_CAP;
    if truncated {
        buf.truncate(READ_CAP);
    }

    // NUL sniff stays alongside the strict UTF-8 check below: NUL bytes are valid
    // UTF-8, so validation alone would return NUL-riddled binaries (and UTF-16 text)
    // as a wall of gibberish "text". The sniff catches those cheaply and skips
    // shipping their content at all.
    if buf.iter().take(BINARY_SNIFF).any(|&b| b == 0) {
        return Ok(FileContent {
            content: String::new(),
            truncated: false,
            binary: true,
        });
    }

    // Strict UTF-8, not lossy: a Latin-1/CP1252 file has no NULs, and lossy-decoding
    // it as editable text meant every accented byte was already U+FFFD in the editor —
    // one save and the original bytes were gone. Non-UTF-8 content is still returned
    // (lossy) so the user can look at it, but flagged `binary` so the frontend opens
    // it read-only and a save can never write the replacement characters back.
    match String::from_utf8(buf) {
        Ok(content) => Ok(FileContent {
            content,
            truncated,
            binary: false,
        }),
        Err(e) => Ok(FileContent {
            content: String::from_utf8_lossy(e.as_bytes()).into_owned(),
            truncated,
            binary: true,
        }),
    }
}

/// Write `bytes` to `path` atomically: temp file in the target's own directory (same
/// filesystem, so the final rename is atomic on APFS), write, fsync, rename over the
/// target. A failure at any step leaves the existing file untouched — `fs::write`
/// truncates first, so ENOSPC/crash/power loss mid-write used to destroy the old
/// content. Does NOT create parent directories.
/// ponytail: fixed tmp name (`.{basename}.nib-tmp`) — fine while saves are serialized
/// per file by a single-user editor; switch to a randomized suffix (tempfile crate) if
/// concurrent writers ever appear.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name = path
        .file_name()
        .ok_or_else(|| format!("not a file path: {}", path.display()))?;
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let tmp = dir.join(format!(".{}.nib-tmp", name.to_string_lossy()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        // fsync before rename: otherwise the rename can hit disk before the data,
        // and a power loss leaves an empty file where the old content was.
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    result.map_err(|e| {
        // Best-effort cleanup; harmless no-op when File::create itself failed.
        let _ = fs::remove_file(&tmp);
        format!("failed to save {}: {e}", path.display())
    })
}

/// Overwrite a file with `content` (the editor's save). Creates the file if missing;
/// does not create parent directories (you can only edit files that already have a home).
#[tauri::command(async)]
pub fn write_file(path: String, content: String) -> Result<(), String> {
    let file = expand_path(&path)?;
    write_atomic(Path::new(&file), content.as_bytes())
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

    /// Fresh per-test scratch dir under the OS temp dir (no tempfile dep in this crate).
    fn scratch_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nib-fs-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn read_utf8_file_is_editable_text() {
        let dir = scratch_dir("utf8");
        let path = dir.join("ok.txt");
        fs::write(&path, "héllo ✓\n").unwrap();
        let got = read_file(path.to_string_lossy().into_owned()).unwrap();
        assert_eq!(got.content, "héllo ✓\n");
        assert!(!got.binary);
        assert!(!got.truncated);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn read_latin1_file_flags_binary_so_editor_is_read_only() {
        // b"caf\xe9" is valid Latin-1 ("café") but invalid UTF-8 and has no NULs.
        // It must come back binary:true; the old lossy decode returned it editable
        // and a save would overwrite \xe9 with U+FFFD.
        let dir = scratch_dir("latin1");
        let path = dir.join("cafe.txt");
        fs::write(&path, b"caf\xe9\n").unwrap();
        let got = read_file(path.to_string_lossy().into_owned()).unwrap();
        assert!(got.binary);
        assert_eq!(got.content, "caf\u{FFFD}\n"); // still viewable, lossily
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_file_round_trips_and_leaves_no_tmp() {
        let dir = scratch_dir("roundtrip");
        let path = dir.join("save.txt");
        fs::write(&path, "old").unwrap();
        write_file(path.to_string_lossy().into_owned(), "new content ✓".to_string()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new content ✓");
        assert!(!dir.join(".save.txt.nib-tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_write_preserves_original_content() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch_dir("atomic");
        let path = dir.join("precious.txt");
        fs::write(&path, "irreplaceable").unwrap();

        // A read-only directory makes the temp-file creation fail, standing in for
        // ENOSPC/crash: the write must error out and the original must survive.
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let result = write_file(path.to_string_lossy().into_owned(), "half-writ".to_string());
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();

        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "irreplaceable");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_file_does_not_create_parent_dirs() {
        let dir = scratch_dir("noparents");
        let path = dir.join("no/such/dir/file.txt");
        assert!(write_file(path.to_string_lossy().into_owned(), "x".to_string()).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
