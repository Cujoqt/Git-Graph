//! Keeps the signed-in user's tokens fresh.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::auth::{AuthError, Endpoints, Tokens, refresh};

/// Refresh this long before the access token expires.
const EARLY_SECS: u64 = 5 * 60;

/// Where the tokens are kept. Error strings must not contain a token.
pub trait TokenStore: Send + Sync {
    fn load(&self) -> Result<Option<Tokens>, String>;
    fn save(&self, t: &Tokens) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

#[derive(Default)]
struct State {
    /// Set when the store refused a write: what it should hold, `Some(None)`
    /// meaning nothing. It wins over the store until a write succeeds.
    unwritten: Option<Option<Tokens>>,
    /// Counts sign-ins and sign-outs, so a refresh can tell it was overtaken.
    generation: u64,
}

pub struct Session {
    inner: Arc<Inner>,
    /// Held across load, refresh and save, as a refresh token works only once.
    refreshing: Arc<tokio::sync::Mutex<()>>,
}

/// What a refresh needs, shared with the task that runs it.
struct Inner {
    ep: Endpoints,
    client_id: String,
    store: Arc<dyn TokenStore>,
    /// Never held across an await, so signing in or out does not wait.
    state: Mutex<State>,
}

impl Session {
    pub fn new(ep: Endpoints, client_id: impl Into<String>, store: Arc<dyn TokenStore>) -> Self {
        let inner = Inner {
            ep,
            client_id: client_id.into(),
            store,
            state: Mutex::default(),
        };
        Self {
            inner: Arc::new(inner),
            refreshing: Arc::default(),
        }
    }

    /// A usable access token, or `None` when signed out. `now` is in Unix
    /// seconds. On `RefreshFailed` the tokens are gone; after any other error
    /// they are kept and it is worth calling again.
    ///
    /// Dropping the future does not stop a refresh that has started: GitHub may
    /// already have retired the old token, so the new pair must still be saved.
    /// Needs a Tokio runtime.
    pub async fn token(&self, now: u64) -> Result<Option<String>, AuthError> {
        self.fetch_token(None, now).await
    }

    /// Like [`Self::token`] after GitHub rejected `rejected`: if that is still
    /// the current access token it is refreshed, however long it claims to have.
    pub async fn token_replacing(
        &self,
        rejected: &str,
        now: u64,
    ) -> Result<Option<String>, AuthError> {
        self.fetch_token(Some(rejected.to_owned()), now).await
    }

    async fn fetch_token(
        &self,
        rejected: Option<String>,
        now: u64,
    ) -> Result<Option<String>, AuthError> {
        let refreshing = self.refreshing.clone().lock_owned().await;
        let inner = self.inner.clone();
        let task = tokio::spawn(async move {
            let _refreshing = refreshing;
            inner.token(rejected.as_deref(), now).await
        });
        task.await
            .unwrap_or_else(|_| Err(AuthError::Bad("the token task did not finish".into())))
    }

    /// An error means the store did not take the tokens: they are used until
    /// the app quits, then lost.
    pub fn sign_in(&self, t: &Tokens) -> Result<(), String> {
        self.inner.replace(Some(t.clone()))
    }

    /// An error means the tokens are still stored: this session is signed out,
    /// but the next start of the app would sign in with them again.
    pub fn sign_out(&self) -> Result<(), String> {
        self.inner.replace(None)
    }

    /// Signs out if `rejected` is still the current access token, so that a
    /// newer sign-in is left alone; says whether it did. Errors as for
    /// [`Self::sign_out`].
    pub fn forget(&self, rejected: &str) -> Result<bool, String> {
        let mut state = self.inner.state();
        match self.inner.current(&mut state) {
            Ok(Some(current)) if current.access_token == rejected => {
                state.generation += 1;
                self.inner.write(&mut state, None).map(|()| true)
            }
            Ok(_) => Ok(false),
            Err(why) => Err(why.to_string()),
        }
    }
}

impl Inner {
    async fn token(&self, rejected: Option<&str>, now: u64) -> Result<Option<String>, AuthError> {
        loop {
            let (current, generation) = {
                let mut state = self.state();
                (self.current(&mut state)?, state.generation)
            };
            let Some(current) = current else {
                return Ok(None);
            };
            if current.expires_at > now.saturating_add(EARLY_SECS)
                && rejected != Some(current.access_token.as_str())
            {
                return Ok(Some(current.access_token));
            }

            let result = refresh(&self.ep, &self.client_id, &current.refresh_token, now).await;
            let mut state = self.state();
            if state.generation != generation {
                // Signed in or out meanwhile; the answer is about old tokens.
                continue;
            }
            return match result {
                Ok(new) => {
                    // A failed write is kept in `state` and retried.
                    let _ = self.write(&mut state, Some(new.clone()));
                    Ok(Some(new.access_token))
                }
                Err(AuthError::RefreshFailed) => {
                    // Another copy of the app may have used the refresh token
                    // first and saved the new pair.
                    let stored = self.current(&mut state)?;
                    if stored.is_some_and(|t| t.refresh_token != current.refresh_token) {
                        continue;
                    }
                    let _ = self.write(&mut state, None);
                    Err(AuthError::RefreshFailed)
                }
                Err(other) => Err(other),
            };
        }
    }

    fn replace(&self, tokens: Option<Tokens>) -> Result<(), String> {
        let mut state = self.state();
        state.generation += 1;
        self.write(&mut state, tokens)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every update is a single assignment, so a poisoned state is sound.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current(&self, state: &mut State) -> Result<Option<Tokens>, AuthError> {
        if let Some(tokens) = state.unwritten.clone() {
            let _ = self.write(state, tokens.clone());
            return Ok(tokens);
        }
        self.store
            .load()
            .map_err(|why| AuthError::Bad(format!("keychain: {why}")))
    }

    fn write(&self, state: &mut State, tokens: Option<Tokens>) -> Result<(), String> {
        let written = match &tokens {
            Some(t) => self.store.save(t),
            None => self.store.clear(),
        };
        state.unwritten = written.is_err().then_some(tokens);
        written
    }
}
