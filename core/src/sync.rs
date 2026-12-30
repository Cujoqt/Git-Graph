//! Polls the repository on screen and says when its picture changes.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::oneshot;

use crate::auth::AuthError;
use crate::backend::unix_now;
use crate::github::GithubError;
use crate::session::Session;
use crate::snapshot::{Fetched, Fetcher, Snapshot};

const INTERVAL: u64 = 10;
const SLOW: u64 = 60;
/// Below this many GraphQL points the polling slows down.
const LOW_BUDGET: u32 = 500;
const MAX_BACKOFF: u64 = 300;
/// GitHub's limits reset within the hour, so a longer wait means the clock is
/// wrong.
const MAX_WAIT: u64 = 3600;
/// The longest single sleep, so that a wake from sleep is soon noticed.
const SLICE: u64 = 10;

/// Seconds to wait before the next poll. `reset_at` and `now` are in Unix
/// seconds; `failures` counts the polls in a row that got no answer.
pub fn next_delay(remaining: u32, reset_at: u64, failures: u32, now: u64) -> u64 {
    // Five doublings already pass the ceiling.
    let backoff = (INTERVAL << failures.min(5)).min(MAX_BACKOFF);
    let budget = match remaining {
        0 => reset_at.saturating_sub(now).min(MAX_WAIT),
        1..LOW_BUDGET => SLOW,
        _ => INTERVAL,
    };
    backoff.max(budget)
}

/// Waits until `secs` have passed by the sleeps or by the clock, whichever says
/// so first: sleeps can stand still while the machine sleeps, and the clock can
/// be set back.
pub async fn wait_for<F: Future<Output = ()>>(
    secs: u64,
    now: impl Fn() -> u64,
    mut sleep: impl FnMut(Duration) -> F,
) {
    let start = now();
    let mut slept = 0;
    while slept < secs && now().saturating_sub(start) < secs {
        let step = (secs - slept).min(SLICE);
        sleep(Duration::from_secs(step)).await;
        slept += step;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncError {
    /// GitHub could not be reached.
    Offline,
    /// An answer that makes no sense.
    Failed,
    /// The system keychain would not open.
    Keychain,
    RateLimited,
    SignedOut,
    /// Deleted, moved, or no longer shared with the app.
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// The repository this is about.
    pub owner: String,
    pub name: String,
    /// When the graph on screen was last known to be true, in Unix seconds.
    pub last_ok_at: Option<u64>,
    pub error: Option<SyncError>,
}

#[derive(Debug, Clone)]
pub enum SyncEvent {
    /// Sent only when something besides `fetched_at` has changed.
    Snapshot(Snapshot),
    /// Sent after every poll.
    Status(SyncStatus),
}

enum Failed {
    SignedOut,
    Github(GithubError),
    /// The token could not be read or refreshed just now.
    Auth(AuthError),
}

/// Polls until the repository is gone or the user is signed out. `now` gives
/// Unix seconds and `pause` waits that many.
pub async fn run<P: Future<Output = ()>>(
    session: &Session,
    fetcher: &mut Fetcher,
    owner: &str,
    name: &str,
    now: impl Fn() -> u64,
    mut pause: impl FnMut(u64) -> P,
    mut emit: impl FnMut(SyncEvent),
) {
    // The last snapshot sent, with `fetched_at` zeroed for comparing.
    let mut sent: Option<Snapshot> = None;
    let mut last_ok_at = None;
    let mut failures: u32 = 0;
    loop {
        let (error, delay) = match poll(session, fetcher, owner, name, &now).await {
            Ok(fetched) => {
                failures = 0;
                let delay = next_delay(fetched.remaining, fetched.reset_at, 0, now());
                let snapshot = fetched.snapshot;
                last_ok_at = Some(snapshot.fetched_at);
                let content = Snapshot {
                    fetched_at: 0,
                    ..snapshot.clone()
                };
                if sent.as_ref() != Some(&content) {
                    sent = Some(content);
                    emit(SyncEvent::Snapshot(snapshot));
                }
                (None, Some(delay))
            }
            Err(Failed::SignedOut) => (Some(SyncError::SignedOut), None),
            Err(Failed::Github(GithubError::Unauthorized)) => (Some(SyncError::SignedOut), None),
            Err(Failed::Github(GithubError::NotFound)) => (Some(SyncError::Gone), None),
            // Redirects are off, so this is a renamed or moved repository.
            Err(Failed::Github(GithubError::Api(why))) if why == "HTTP 301" => {
                (Some(SyncError::Gone), None)
            }
            Err(Failed::Github(GithubError::RateLimited { reset_at })) => {
                let wait = reset_at.saturating_sub(now()).clamp(SLOW, MAX_WAIT);
                (Some(SyncError::RateLimited), Some(wait))
            }
            Err(failed) => {
                failures = failures.saturating_add(1);
                let mut delay = next_delay(u32::MAX, 0, failures, now());
                // Asking again soon will not change an answer GitHub did give.
                if matches!(failed, Failed::Github(GithubError::Api(_))) {
                    delay = delay.max(SLOW);
                }
                let error = match failed {
                    Failed::Github(GithubError::Network(_))
                    | Failed::Auth(AuthError::Network(_)) => SyncError::Offline,
                    // `Session` marks what its store refused this way.
                    Failed::Auth(AuthError::Bad(why)) if why.starts_with("keychain:") => {
                        SyncError::Keychain
                    }
                    _ => SyncError::Failed,
                };
                (Some(error), Some(delay))
            }
        };
        emit(SyncEvent::Status(SyncStatus {
            owner: owner.to_owned(),
            name: name.to_owned(),
            last_ok_at,
            error,
        }));
        let Some(delay) = delay else { return };
        pause(delay).await;
    }
}

/// One fetch, renewing a token that GitHub rejects.
async fn poll(
    session: &Session,
    fetcher: &mut Fetcher,
    owner: &str,
    name: &str,
    now: &impl Fn() -> u64,
) -> Result<Fetched, Failed> {
    let token = usable(session.token(now()).await)?;
    match fetcher.fetch(&token, owner, name, now()).await {
        Err(GithubError::Unauthorized) => {}
        other => return other.map_err(Failed::Github),
    }
    let token = usable(session.token_replacing(&token, now()).await)?;
    let again = fetcher.fetch(&token, owner, name, now()).await;
    if matches!(again, Err(GithubError::Unauthorized)) {
        // A fresh token that is rejected is no use to keep. If the store
        // refuses, the session still counts as signed out.
        let _ = session.forget(&token);
    }
    again.map_err(Failed::Github)
}

fn usable(token: Result<Option<String>, AuthError>) -> Result<String, Failed> {
    match token {
        Ok(Some(token)) => Ok(token),
        Ok(None) | Err(AuthError::RefreshFailed) => Err(Failed::SignedOut),
        Err(error) => Err(Failed::Auth(error)),
    }
}

/// Runs one watch at a time. A watch that has been stopped or replaced emits
/// nothing more, whatever it was in the middle of.
#[derive(Default)]
pub struct Watcher {
    current: Mutex<Option<Watch>>,
}

struct Watch {
    /// Held while emitting, so that stopping waits for an event on its way.
    live: Arc<Mutex<bool>>,
    /// Dropped to end the loop. Dropping the watcher does this too.
    _stop: oneshot::Sender<()>,
}

impl Watcher {
    /// [`run`] on a task of its own, by the real clock. Needs a Tokio runtime.
    /// `emit` must not call back into the watcher.
    pub fn start(
        &self,
        session: Arc<Session>,
        mut fetcher: Fetcher,
        owner: String,
        name: String,
        emit: impl Fn(SyncEvent) + Send + 'static,
    ) {
        let mut current = self.current();
        silence(current.take());
        let live = Arc::new(Mutex::new(true));
        let (stop, stopped) = oneshot::channel();
        *current = Some(Watch {
            live: live.clone(),
            _stop: stop,
        });
        let emit = move |event| {
            let live = locked(&live);
            if *live {
                emit(event);
            }
        };
        tokio::spawn(async move {
            // Dropping `run` part way is safe: a refresh runs on its own task.
            let pause = |secs| wait_for(secs, unix_now, tokio::time::sleep);
            tokio::select! {
                _ = stopped => {}
                () = run(&session, &mut fetcher, &owner, &name, unix_now, pause, emit) => {}
            }
        });
    }

    pub fn stop(&self) {
        silence(self.current().take());
    }

    fn current(&self) -> MutexGuard<'_, Option<Watch>> {
        locked(&self.current)
    }
}

fn silence(watch: Option<Watch>) {
    if let Some(watch) = watch {
        *locked(&watch.live) = false;
    }
}

/// Every update here is a single assignment, so a poisoned value is sound.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
