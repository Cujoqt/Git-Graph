//! Sign-in, GitHub queries and polling for Git-Graph. Kept free of Tauri so it
//! can be built and tested on any machine.

pub mod auth;
pub mod backend;
pub mod github;
pub mod session;
pub mod snapshot;
pub mod sync;
