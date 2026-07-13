mod agents;
mod config;
mod cwd;
mod fs;
mod git;
mod pty;
mod state;

use pty::Registry;
use tauri::menu::{MenuBuilder, PredefinedMenuItem, SubmenuBuilder};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        // Minimal menu: keep only the app menu (About/Quit). The default macOS menu's
        // accelerators (Cmd+W close, Cmd+C/V/T…) would otherwise intercept our keybindings
        // before the webview sees them, so we omit them and let JS own all shortcuts.
        .menu(|handle| {
            let app_menu = SubmenuBuilder::new(handle, "nib")
                .item(&PredefinedMenuItem::about(handle, None, None)?)
                .separator()
                .item(&PredefinedMenuItem::quit(handle, None)?)
                .build()?;
            MenuBuilder::new(handle).item(&app_menu).build()
        })
        .manage(Registry::default())
        .setup(|app| {
            agents::spawn_monitor(app.handle().clone());
            config::spawn_config_watch(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pty::create_session,
            pty::write_pty,
            pty::ack_pty,
            pty::resize_pty,
            pty::close_session,
            pty::session_cwd,
            config::load_config,
            config::save_config,
            config::settings_path,
            state::load_state,
            state::save_state,
            fs::list_dir,
            fs::read_file,
            fs::write_file,
            git::git_status,
            git::git_file_diff,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
