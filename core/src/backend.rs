//! What the app's commands do. Failures are fixed words, so nothing from
//! GitHub or the keychain, a token least of all, can reach the web view.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::watch;

use crate::auth::{AuthError, DeviceCode, Endpoints, start_device, wait_for_device};
use crate::github::{Github, GithubError, Repo};
use crate::session::{Session, TokenStore};
use crate::snapshot::Fetcher;
use crate::sync::{SyncEvent, Watcher};

/// One of the words below; the web view turns it into a sentence.
pub type Failure = &'static str;

const SIGNED_OUT: Failure = "signedOut";
const SIGNED_OUT_NOT_REMOVED: Failure = "signedOutNotRemoved";
const OFFLINE: Failure = "offline";
const RATE_LIMITED: Failure = "rateLimited";
const EXPIRED: Failure = "expired";
const DENIED: Failure = "denied";
/// Another sign-in, or leaving the screen, replaced this one.
const CANCELLED: Failure = "cancelled";
/// Signed in, but only until the app quits.
const NOT_SAVED: Failure = "notSaved";
const NOT_REMOVED: Failure = "notRemoved";
const FAILED: Failure = "failed";

/// The part of a [`DeviceCode`] that the user is shown.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInPrompt {
    pub user_code: String,
    pub verification_uri: String,
}

pub struct Backend {
    ep: Endpoints,
    client_id: String,
    session: Arc<Session>,
    github: Github,
    watcher: Watcher,
    /// The code not yet waited on. Locked whenever `attempt` changes.
    pending: Mutex<Option<DeviceCode>>,
    /// Counts sign-ins started and cancelled, to stop the ones replaced.
    attempt: watch::Sender<u64>,
}

impl Backend {
    pub fn new(ep: Endpoints, client_id: impl Into<String>, store: Arc<dyn TokenStore>) -> Self {
        let client_id = client_id.into();
        Self {
            session: Arc::new(Session::new(ep.clone(), client_id.clone(), store)),
            github: Github::new(ep.clone()),
            watcher: Watcher::default(),
            ep,
            client_id,
            pending: Mutex::default(),
            attempt: watch::Sender::new(0),
        }
    }

    /// True while tokens are held, even if they cannot be refreshed just now.
    pub async fn signed_in(&self, now: u64) -> bool {
        !matches!(
            self.session.token(now).await,
            Ok(None) | Err(AuthError::RefreshFailed)
        )
    }

    pub async fn sign_in_start(&self) -> Result<SignInPrompt, Failure> {
        let attempt = self.supersede();
        let code = start_device(&self.ep, &self.client_id)
            .await
            .map_err(auth_failure)?;
        let mut pending = self.pending();
        if *self.attempt.borrow() != attempt {
            return Err(CANCELLED);
        }
        let prompt = SignInPrompt {
            user_code: code.user_code.clone(),
            verification_uri: code.verification_uri.clone(),
        };
        *pending = Some(code);
        Ok(prompt)
    }

    /// Returns once the user has entered the code from [`Self::sign_in_start`].
    pub async fn sign_in_wait(&self) -> Result<(), Failure> {
        self.sign_in_wait_with(unix_now, tokio::time::sleep).await
    }

    /// [`Self::sign_in_wait`] with the clock and the pauses passed in.
    pub async fn sign_in_wait_with<F: Future<Output = ()>>(
        &self,
        now: impl Fn() -> u64,
        sleep: impl FnMut(Duration) -> F,
    ) -> Result<(), Failure> {
        let (code, mut replaced) = {
            let mut pending = self.pending();
            let code = pending.take().ok_or(CANCELLED)?;
            (code, self.attempt.subscribe())
        };
        let tokens = tokio::select! {
            _ = replaced.changed() => return Err(CANCELLED),
            waited = wait_for_device(&self.ep, &self.client_id, &code, now, sleep) => {
                waited.map_err(auth_failure)?
            }
        };
        let _pending = self.pending();
        if replaced.has_changed().unwrap_or(true) {
            return Err(CANCELLED);
        }
        self.session.sign_in(&tokens).map_err(|_| NOT_SAVED)
    }

    pub fn sign_in_cancel(&self) {
        self.supersede();
    }

    pub fn sign_out(&self) -> Result<(), Failure> {
        self.supersede();
        self.watcher.stop();
        self.session.sign_out().map_err(|_| NOT_REMOVED)
    }

    /// Polls a repository, replacing any watch under way. Needs a Tokio
    /// runtime.
    pub fn watch(&self, owner: String, name: String, emit: impl Fn(SyncEvent) + Send + 'static) {
        self.watcher.start(
            self.session.clone(),
            Fetcher::new(Github::new(self.ep.clone())),
            owner,
            name,
            emit,
        );
    }

    pub fn unwatch(&self) {
        self.watcher.stop();
    }

    pub async fn list_repos(&self, now: u64) -> Result<Vec<Repo>, Failure> {
        let token = self.session.token(now).await.map_err(auth_failure)?;
        let mut token = token.ok_or(SIGNED_OUT)?;
        let mut listed = self.github.list_repos(&token).await;
        if listed == Err(GithubError::Unauthorized) {
            let fresh = self.session.token_replacing(&token, now).await;
            token = fresh.map_err(auth_failure)?.ok_or(SIGNED_OUT)?;
            listed = self.github.list_repos(&token).await;
        }
        match listed {
            Ok(repos) => Ok(repos),
            // A fresh token that is rejected is no use to keep.
            Err(GithubError::Unauthorized) => {
                let failure = match self.session.forget(&token) {
                    Ok(true) => SIGNED_OUT,
                    // A newer sign-in replaced that token; it stands.
                    Ok(false) if self.signed_in(now).await => return Err(FAILED),
                    Ok(false) => SIGNED_OUT,
                    Err(_) => SIGNED_OUT_NOT_REMOVED,
                };
                self.watcher.stop();
                Err(failure)
            }
            Err(GithubError::RateLimited { .. }) => Err(RATE_LIMITED),
            Err(GithubError::Network(_)) => Err(OFFLINE),
            Err(GithubError::NotFound | GithubError::Api(_)) => Err(FAILED),
        }
    }

    /// Ends any sign-in under way and numbers the next one.
    fn supersede(&self) -> u64 {
        let mut pending = self.pending();
        *pending = None;
        self.attempt.send_modify(|attempt| *attempt += 1);
        *self.attempt.borrow()
    }

    fn pending(&self) -> MutexGuard<'_, Option<DeviceCode>> {
        // Every update is a single assignment, so a poisoned value is sound.
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn auth_failure(err: AuthError) -> Failure {
    match err {
        AuthError::Expired => EXPIRED,
        AuthError::Denied => DENIED,
        AuthError::RefreshFailed => SIGNED_OUT,
        AuthError::Network(_) => OFFLINE,
        AuthError::DeviceFlowDisabled | AuthError::Bad(_) => FAILED,
    }
}

/// The time the commands pass in as `now`.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
