// Stops a console window opening next to the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod keychain;

fn main() {
    tauri::Builder::default()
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
