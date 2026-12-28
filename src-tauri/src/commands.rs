//! The web view's commands, each a thin call into `gitgraph_core::backend`.

use std::sync::Arc;

use gitgraph_core::auth::Endpoints;
use gitgraph_core::backend::{Backend, Failure, SignInPrompt, unix_now};
use gitgraph_core::github::Repo;
use gitgraph_core::sync::SyncEvent;
use tauri::{AppHandle, Emitter, State};

use crate::keychain::KeychainStore;

/// Both are public. A fork sets its own when building; see
/// `docs/register-github-app.md`.
const CLIENT_ID: &str = match option_env!("GITGRAPH_CLIENT_ID") {
    Some(id) => id,
    None => "Iv23liGHlZWbr5r40E2F",
};
const APP_SLUG: &str = match option_env!("GITGRAPH_APP_SLUG") {
    Some(slug) => slug,
    None => "livegitgraph",
};

pub fn backend() -> Backend {
    Backend::new(Endpoints::github(), CLIENT_ID, Arc::new(KeychainStore))
}

#[tauri::command]
pub async fn signed_in(backend: State<'_, Backend>) -> Result<bool, Failure> {
    Ok(backend.signed_in(unix_now()).await)
}

#[tauri::command]
pub async fn sign_in_start(backend: State<'_, Backend>) -> Result<SignInPrompt, Failure> {
    backend.sign_in_start().await
}

#[tauri::command]
pub async fn sign_in_wait(backend: State<'_, Backend>) -> Result<(), Failure> {
    backend.sign_in_wait().await
}

#[tauri::command]
pub fn sign_in_cancel(backend: State<'_, Backend>) {
    backend.sign_in_cancel();
}

#[tauri::command]
pub async fn sign_out(backend: State<'_, Backend>) -> Result<(), Failure> {
    backend.sign_out()
}

#[tauri::command]
pub async fn list_repos(backend: State<'_, Backend>) -> Result<Vec<Repo>, Failure> {
    backend.list_repos(unix_now()).await
}

/// Polls a repository in place of any watched before, sending `snapshot` and
/// `sync-status` events.
// Async, as the poll is started on the runtime.
#[tauri::command]
pub async fn watch(
    app: AppHandle,
    backend: State<'_, Backend>,
    owner: String,
    name: String,
) -> Result<(), Failure> {
    backend.watch(owner, name, move |event| {
        // Nobody to tell if the window has gone.
        let _ = match event {
            SyncEvent::Snapshot(snapshot) => app.emit("snapshot", snapshot),
            SyncEvent::Status(status) => app.emit("sync-status", status),
        };
    });
    Ok(())
}

// Async to stay off the main thread, which an event may be waiting for.
#[tauri::command]
pub async fn unwatch(backend: State<'_, Backend>) -> Result<(), Failure> {
    backend.unwatch();
    Ok(())
}

#[tauri::command]
pub fn install_url() -> String {
    format!("https://github.com/apps/{APP_SLUG}/installations/new")
}
