//! User config (ADR-0005): a hand-editable `settings.json` in the OS config dir, Zed-style.
//! The file is the source of truth — edit it directly and the app hot-reloads it (see
//! `spawn_config_watch`), or use the Settings dialog which writes the same file. Missing file →
//! defaults are written so there's something to edit; a corrupt file degrades to defaults
//! rather than failing.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

const CONFIG_VERSION: u32 = 1;

/// A named shell profile the user can launch instead of the auto-detected login shell.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub shell: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub font_family: String,
    pub font_size: u32,
    /// Override the detected login shell (absolute path). `None` = auto-detect.
    pub shell: Option<String>,
    pub theme: String,
    /// Render terminals with the WebGL renderer. Off = xterm's DOM renderer: slower on heavy
    /// output, but a known escape hatch when a GPU/driver combo flickers or renders wrong.
    #[serde(default = "default_webgl")]
    pub webgl: bool,
    /// Keyboard-shortcut overrides: combo string → command id. Empty = use defaults.
    #[serde(default)]
    pub keybindings: std::collections::HashMap<String, String>,
    /// Named shell profiles the user can launch. Empty = none configured.
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

// `#[serde(default)]` on a bool would deserialize a missing `webgl` to false; existing
// settings.json files predate the field and must keep the renderer they've always had.
fn default_webgl() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: CONFIG_VERSION,
            font_family: "ui-monospace, \"SF Mono\", Menlo, Consolas, monospace".to_string(),
            font_size: 13,
            shell: None,
            theme: "dark".to_string(),
            webgl: default_webgl(),
            keybindings: std::collections::HashMap::new(),
            profiles: Vec::new(),
        }
    }
}

/// Absolute path to `settings.json` in the app config dir.
fn settings_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("settings.json"))
}

/// Write the config as pretty JSON, creating the dir. Best-effort. Atomic (temp+rename,
/// see `fs::write_atomic`): settings.json holds hand-authored keybindings/profiles, and a
/// torn write on crash would silently destroy them.
fn write_settings(path: &Path, cfg: &Config) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = crate::fs::write_atomic(path, text.as_bytes());
    }
}

/// Parse settings.json, distinguishing the cases the callers must treat differently:
/// `Ok(Some)` = parsed, `Ok(None)` = file missing/unreadable, `Err` = present but invalid
/// JSON (a hand-edit typo — the case that must NOT silently become defaults).
fn parse_settings(path: &Path) -> Result<Option<Config>, ()> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|_| ()),
        Err(_) => Ok(None),
    }
}

/// Read the config for app boot: missing file → write and return defaults; corrupt file →
/// back the user's authored bytes up to `settings.json.bak`, leave the original in place
/// for fixing, and run on defaults. The .bak matters because the destructive path is the
/// user later hitting Save in the Settings dialog, which overwrites the file with whatever
/// the app is running — without a backup that would be the last copy of their
/// keybindings/profiles.
fn read_settings(path: &Path) -> Config {
    match parse_settings(path) {
        Ok(Some(cfg)) => cfg,
        Ok(None) => {
            let cfg = Config::default();
            write_settings(path, &cfg);
            cfg
        }
        Err(()) => {
            let _ = fs::copy(path, path.with_extension("json.bak"));
            Config::default()
        }
    }
}

#[tauri::command]
pub fn load_config(app: AppHandle) -> Config {
    match settings_file(&app) {
        Some(path) => read_settings(&path),
        None => Config::default(),
    }
}

#[tauri::command]
pub fn save_config(app: AppHandle, config: Config) -> Result<(), String> {
    let path = settings_file(&app).ok_or("no config dir")?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    crate::fs::write_atomic(&path, text.as_bytes())
}

/// Ensure `settings.json` exists (writing defaults if not) and return its absolute path,
/// so the frontend can open it in the OS editor — Zed's "Open settings.json".
#[tauri::command]
pub fn settings_path(app: AppHandle) -> Result<String, String> {
    let path = settings_file(&app).ok_or("no config dir")?;
    if !path.exists() {
        write_settings(&path, &Config::default());
    }
    Ok(path.to_string_lossy().into_owned())
}

/// Watch `settings.json` and hot-reload it: emit `config-changed` (the parsed `Config`)
/// whenever the file's modified-time changes. ponytail: 1s mtime poll reusing the app's
/// existing polling-thread pattern — no `notify` dep; swap for `notify` if sub-second
/// latency ever matters. A save from the Settings dialog also trips this, which just
/// re-applies the same config (idempotent), so there's no write loop.
pub fn spawn_config_watch(app: AppHandle) {
    thread::spawn(move || {
        let Some(path) = settings_file(&app) else {
            return;
        };
        let mtime = || fs::metadata(&path).and_then(|m| m.modified()).ok();
        let mut last = mtime();
        loop {
            thread::sleep(Duration::from_secs(1));
            let cur = mtime();
            if cur != last {
                last = cur;
                if cur.is_some() {
                    // Emit only on a successful parse. A hand-edit typo used to emit
                    // Config::default() here, silently resetting the running app's
                    // keybindings/profiles — and a subsequent Settings-dialog Save then
                    // wrote those defaults over the user's file. Skipping the emit keeps
                    // the last-good config live; the user fixes the typo and the next
                    // mtime tick applies it.
                    if let Ok(Some(cfg)) = parse_settings(&path) {
                        let _ = app.emit("config-changed", cfg);
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trips() {
        let mut keybindings = std::collections::HashMap::new();
        keybindings.insert("cmd+t".to_string(), "tab.new".to_string());
        let cfg = Config {
            version: 1,
            font_family: "Menlo".to_string(),
            font_size: 15,
            shell: Some("/bin/fish".to_string()),
            theme: "light".to_string(),
            webgl: false,
            keybindings,
            profiles: vec![Profile {
                name: "bash".to_string(),
                shell: "/bin/bash".to_string(),
                args: vec!["-l".to_string()],
                cwd: Some("/tmp".to_string()),
            }],
        };
        let text = serde_json::to_string_pretty(&cfg).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(cfg, back);
    }

    #[test]
    fn missing_keybindings_and_profiles_default_empty() {
        // An older settings.json lacking the new fields still deserializes, with both
        // new fields defaulting to empty (backward compat).
        let cfg: Config = serde_json::from_str(
            r#"{"version":1,"font_family":"Menlo","font_size":13,"shell":null,"theme":"dark"}"#,
        )
        .unwrap();
        assert!(cfg.keybindings.is_empty());
        assert!(cfg.profiles.is_empty());
    }

    #[test]
    fn corrupt_settings_boot_backs_up_and_defaults_without_clobbering() {
        // A hand-edit typo must not cost the user their authored config: boot falls back to
        // defaults, but the original bytes are preserved twice over — untouched in place AND
        // copied to settings.json.bak (which survives a later Settings-dialog Save).
        let dir = std::env::temp_dir().join(format!("nib-cfg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let authored = r#"{ "font_size": 15, TYPO"#;
        std::fs::write(&path, authored).unwrap();

        let cfg = read_settings(&path);
        assert_eq!(cfg, Config::default());
        // Original left in place for the user to fix…
        assert_eq!(std::fs::read_to_string(&path).unwrap(), authored);
        // …and backed up so a subsequent Save can't destroy the last copy.
        let bak = path.with_extension("json.bak");
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), authored);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_settings_triage_drives_the_watcher_skip() {
        // The watcher emits config-changed only on Ok(Some(_)); Err (typo mid-edit) must be
        // distinguishable from Ok(None) (missing), or a typo silently resets the live app.
        let dir = std::env::temp_dir().join(format!("nib-cfg-triage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        assert_eq!(parse_settings(&path), Ok(None), "missing file");
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(parse_settings(&path), Err(()), "corrupt file");
        std::fs::write(&path, r#"{"font_size": 20}"#).unwrap();
        assert!(matches!(parse_settings(&path), Ok(Some(c)) if c.font_size == 20));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_webgl_defaults_on_not_off() {
        // A settings.json written before the `webgl` field existed must keep the renderer it
        // has always had. Plain `#[serde(default)]` on a bool would silently turn it off.
        let cfg: Config = serde_json::from_str(
            r#"{"version":1,"font_family":"Menlo","font_size":13,"shell":null,"theme":"dark"}"#,
        )
        .unwrap();
        assert!(cfg.webgl);
        // An explicit `false` still round-trips as false.
        let off: Config = serde_json::from_str(r#"{"webgl": false}"#).unwrap();
        assert!(!off.webgl);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        // A sparse settings.json (only font_size) fills the rest from defaults.
        let cfg: Config = serde_json::from_str(r#"{"font_size": 20}"#).unwrap();
        assert_eq!(cfg.font_size, 20);
        assert_eq!(cfg.version, CONFIG_VERSION);
        assert_eq!(cfg.shell, None);
        assert_eq!(cfg.theme, "dark");
    }

    #[test]
    fn corrupt_json_degrades_to_default() {
        // A broken file parses to defaults rather than failing.
        let cfg: Config = serde_json::from_str("{ not json").unwrap_or_default();
        assert_eq!(cfg, Config::default());
    }
}
