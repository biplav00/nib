//! App-managed state (ADR-0005): the session layout, as JSON in the OS data dir.
//! Restored on launch; corrupt/missing → empty object (the UI opens a fresh tab).
//!
//! The state is stored as an arbitrary `serde_json::Value` so the frontend can evolve the
//! layout shape (e.g. a pane split-tree) without any backend change — the backend just
//! persists and returns whatever JSON it's given.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use tauri::{AppHandle, Manager};

fn state_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("state.json"))
}

#[tauri::command]
pub fn load_state(app: AppHandle) -> Value {
    let Some(path) = state_path(&app) else {
        return Value::Null;
    };
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
        Err(_) => Value::Null,
    }
}

#[tauri::command]
pub fn save_state(app: AppHandle, state: Value) {
    let Some(path) = state_path(&app) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&state) {
        // Atomic: a torn write would parse as null on next launch and lose every tab.
        let _ = crate::fs::write_atomic(&path, text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    #[test]
    fn arbitrary_json_round_trips() {
        // An arbitrary, nested layout (e.g. a pane split-tree) survives serialize→parse
        // unchanged — the backend is schema-agnostic.
        let s = json!({
            "version": 2,
            "root": {
                "split": "horizontal",
                "children": [
                    { "leaf": { "title": "zsh", "cwd": "/tmp" } },
                    { "leaf": { "title": "vim", "cwd": null } },
                ],
            },
        });
        let text = serde_json::to_string_pretty(&s).unwrap();
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn corrupt_json_falls_back_to_null() {
        let back: Value = serde_json::from_str("{ not json").unwrap_or(Value::Null);
        assert_eq!(back, Value::Null);
    }
}
