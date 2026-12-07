mod agents;
mod config;
mod cwd;
mod fs;
mod git;
mod pty;
mod state;

use pty::Registry;
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::Emitter;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        // Minimal menu: keep only the app menu (About/Quit). The default macOS menu's
        // accelerators (Cmd+W close, Cmd+C/V/T…) would otherwise intercept our keybindings
        // before the webview sees them, so we omit them and let JS own all shortcuts.
        .menu(|handle| {
            // Custom Quit instead of PredefinedMenuItem::quit: the predefined item exits the
            // process directly WITHOUT firing the webview's close-requested event, so Cmd+Q
            // would silently destroy unsaved editor edits. This one only emits
            // "quit-requested"; the frontend runs its dirty-check and destroys the window
            // itself (requestAppClose in App.tsx).
            let quit = MenuItemBuilder::with_id("quit", "Quit nib")
                .accelerator("CmdOrCtrl+Q")
                .build(handle)?;
            let app_menu = SubmenuBuilder::new(handle, "nib")
                .item(&PredefinedMenuItem::about(handle, None, None)?)
                .separator()
                .item(&quit)
                .build()?;
            MenuBuilder::new(handle).item(&app_menu).build()
        })
        .on_menu_event(|app, event| {
            if event.id().as_ref() == "quit" {
                let _ = app.emit_to("main", "quit-requested", ());
            }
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
            pty::write_pty_bytes,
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
