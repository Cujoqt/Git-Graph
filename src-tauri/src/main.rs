// Stops a console window opening next to the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[allow(dead_code)] // Nothing signs in yet.
mod keychain;

fn main() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running Git-Graph");
}
