use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use serde::Serialize;

const READ_CAP: usize = 1_000_000;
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

pub(crate) fn expand_path(path: &str) -> Result<String, String> {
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

pub(crate) fn home_dir() -> Result<String, String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map_err(|_| "could not determine home directory".to_string())
}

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
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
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

    let mut buf = Vec::new();
    let read = (&mut f)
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

    match String::from_utf8(buf) {
        Ok(content) => Ok(FileContent {
            content,
            truncated,
            binary: false,
        }),
        Err(e) if truncated && e.utf8_error().error_len().is_none() => {
            let valid = e.utf8_error().valid_up_to();
            let mut b = e.into_bytes();
            b.truncate(valid);
            Ok(FileContent {
                content: String::from_utf8(b).unwrap_or_default(),
                truncated,
                binary: false,
            })
        }
        Err(e) => Ok(FileContent {
            content: String::from_utf8_lossy(e.as_bytes()).into_owned(),
            truncated,
            binary: true,
        }),
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dest = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = dest
        .file_name()
        .ok_or_else(|| format!("not a file path: {}", dest.display()))?;
    let dir = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let tmp = dir.join(format!(".{}.nib-tmp", name.to_string_lossy()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        if let Ok(meta) = fs::metadata(&dest) {
            let _ = f.set_permissions(meta.permissions());
        }
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, &dest)
    })();
    result.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("failed to save {}: {e}", path.display())
    })
}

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
        assert_eq!(
            order,
            ["alpha", "Bravo", "apple.txt", "beta.txt", "Zebra.txt"]
        );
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
        let dir = scratch_dir("latin1");
        let path = dir.join("cafe.txt");
        fs::write(&path, b"caf\xe9\n").unwrap();
        let got = read_file(path.to_string_lossy().into_owned()).unwrap();
        assert!(got.binary);
        assert_eq!(got.content, "caf\u{FFFD}\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_file_round_trips_and_leaves_no_tmp() {
        let dir = scratch_dir("roundtrip");
        let path = dir.join("save.txt");
        fs::write(&path, "old").unwrap();
        write_file(
            path.to_string_lossy().into_owned(),
            "new content ✓".to_string(),
        )
        .unwrap();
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

    #[test]
    fn save_preserves_file_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch_dir("mode");
        let path = dir.join("secret");
        fs::write(&path, "token").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        write_file(path.to_string_lossy().into_owned(), "new-token".to_string()).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "mode widened on save");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_writes_through_a_symlink() {
        use std::os::unix::fs::symlink;
        let dir = scratch_dir("symlink");
        let real = dir.join("real.txt");
        let link = dir.join("link.txt");
        fs::write(&real, "original").unwrap();
        symlink(&real, &link).unwrap();
        write_file(link.to_string_lossy().into_owned(), "edited".to_string()).unwrap();
        assert_eq!(
            fs::read_to_string(&real).unwrap(),
            "edited",
            "edit didn't reach real file"
        );
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "link destroyed"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn oversized_utf8_split_midcodepoint_stays_text() {
        let dir = scratch_dir("bigutf8");
        let path = dir.join("big.txt");
        let mut data = vec![b'a'; READ_CAP - 1];
        data.extend_from_slice("✓".as_bytes());
        data.extend_from_slice(&[b'b'; 100]);
        fs::write(&path, &data).unwrap();
        let got = read_file(path.to_string_lossy().into_owned()).unwrap();
        assert!(got.truncated);
        assert!(
            !got.binary,
            "valid UTF-8 shown as binary because of a split codepoint"
        );
        assert!(got.content.starts_with("aaa"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
