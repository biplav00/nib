use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

const CONFIG_VERSION: u32 = 1;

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
    pub shell: Option<String>,
    pub theme: String,
    #[serde(default = "default_webgl")]
    pub webgl: bool,
    #[serde(default)]
    pub keybindings: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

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

fn settings_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("settings.json"))
}

fn write_settings(path: &Path, cfg: &Config) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = crate::fs::write_atomic(path, text.as_bytes());
    }
}

fn parse_settings(path: &Path) -> Result<Option<Config>, ()> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|_| ()),
        Err(_) => Ok(None),
    }
}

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

#[tauri::command]
pub fn settings_path(app: AppHandle) -> Result<String, String> {
    let path = settings_file(&app).ok_or("no config dir")?;
    if !path.exists() {
        write_settings(&path, &Config::default());
    }
    Ok(path.to_string_lossy().into_owned())
}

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
        let cfg: Config = serde_json::from_str(
            r#"{"version":1,"font_family":"Menlo","font_size":13,"shell":null,"theme":"dark"}"#,
        )
        .unwrap();
        assert!(cfg.keybindings.is_empty());
        assert!(cfg.profiles.is_empty());
    }

    #[test]
    fn corrupt_settings_boot_backs_up_and_defaults_without_clobbering() {
        let dir = std::env::temp_dir().join(format!("nib-cfg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let authored = r#"{ "font_size": 15, TYPO"#;
        std::fs::write(&path, authored).unwrap();

        let cfg = read_settings(&path);
        assert_eq!(cfg, Config::default());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), authored);
        let bak = path.with_extension("json.bak");
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), authored);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_settings_triage_drives_the_watcher_skip() {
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
        let cfg: Config = serde_json::from_str(
            r#"{"version":1,"font_family":"Menlo","font_size":13,"shell":null,"theme":"dark"}"#,
        )
        .unwrap();
        assert!(cfg.webgl);
        let off: Config = serde_json::from_str(r#"{"webgl": false}"#).unwrap();
        assert!(!off.webgl);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let cfg: Config = serde_json::from_str(r#"{"font_size": 20}"#).unwrap();
        assert_eq!(cfg.font_size, 20);
        assert_eq!(cfg.version, CONFIG_VERSION);
        assert_eq!(cfg.shell, None);
        assert_eq!(cfg.theme, "dark");
    }

    #[test]
    fn corrupt_json_degrades_to_default() {
        let cfg: Config = serde_json::from_str("{ not json").unwrap_or_default();
        assert_eq!(cfg, Config::default());
    }
}
