// Stops a console window opening next to the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod keychain;

use tauri::Manager;

fn main() {
    tauri::Builder::default()
        // First, so that a second copy ends before it touches the sign-in.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .manage(commands::backend())
        .invoke_handler(tauri::generate_handler![
            commands::signed_in,
            commands::sign_in_start,
            commands::sign_in_wait,
            commands::sign_in_cancel,
            commands::sign_out,
            commands::list_repos,
            commands::watch,
            commands::unwatch,
            commands::install_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Git-Graph");
}
