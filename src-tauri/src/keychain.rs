//! Tokens in the system keychain, as one JSON entry.

use gitgraph_core::auth::Tokens;
use gitgraph_core::session::TokenStore;
use keyring::{Entry, Error};

const SERVICE: &str = "io.github.cujoqt.gitgraph";
const ACCOUNT: &str = "tokens";

pub struct KeychainStore;

fn entry() -> Result<Entry, String> {
    Entry::new(SERVICE, ACCOUNT).map_err(describe)
}

/// `Display` only: some errors carry the stored bytes, which `Debug` prints.
fn describe(err: Error) -> String {
    err.to_string()
}

impl TokenStore for KeychainStore {
    fn load(&self) -> Result<Option<Tokens>, String> {
        match entry()?.get_password() {
            // An unreadable entry counts as signed out; signing in replaces it.
            Ok(json) => Ok(Tokens::from_secret_json(&json)),
            Err(Error::NoEntry | Error::BadEncoding(_)) => Ok(None),
            Err(err) => Err(describe(err)),
        }
    }

    fn save(&self, t: &Tokens) -> Result<(), String> {
        entry()?.set_password(&t.to_secret_json()).map_err(describe)
    }

    fn clear(&self) -> Result<(), String> {
        match entry()?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(err) => Err(describe(err)),
        }
    }
}
