use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitgraph_core::auth::*;
use gitgraph_core::session::*;
use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const NOW: u64 = 1_000_000;

#[derive(Default)]
struct Memory {
    tokens: Mutex<Option<Tokens>>,
    fail_load: AtomicBool,
    fail_save: AtomicBool,
    fail_clear: AtomicBool,
}

impl Memory {
    fn access(&self) -> Option<String> {
        let tokens = self.tokens.lock().unwrap();
        tokens.as_ref().map(|t| t.access_token.clone())
    }
}

impl TokenStore for Memory {
    fn load(&self) -> Result<Option<Tokens>, String> {
        if self.fail_load.load(Ordering::SeqCst) {
            return Err("locked".into());
        }
        Ok(self.tokens.lock().unwrap().clone())
    }

    fn save(&self, t: &Tokens) -> Result<(), String> {
        if self.fail_save.load(Ordering::SeqCst) {
            return Err("locked".into());
        }
        *self.tokens.lock().unwrap() = Some(t.clone());
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        if self.fail_clear.load(Ordering::SeqCst) {
            return Err("locked".into());
        }
        *self.tokens.lock().unwrap() = None;
        Ok(())
    }
}

fn pair(name: &str, expires_at: u64) -> Tokens {
    Tokens {
        access_token: format!("{name}_access"),
        refresh_token: format!("{name}_refresh"),
        expires_at,
    }
}

fn session(server: &MockServer, stored: Option<Tokens>) -> (Session, Arc<Memory>) {
    let store = Arc::new(Memory::default());
    *store.tokens.lock().unwrap() = stored;
    let ep = Endpoints {
        web: server.uri(),
        api: server.uri(),
    };
    (Session::new(ep, "cid", store.clone()), store)
}

fn new_pair_reply() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "access_token": "new_access",
        "refresh_token": "new_refresh",
        "expires_in": 28800
    }))
}

/// A server that expects exactly `requests` refreshes of the old token.
async fn server(requests: u64, reply: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/login/oauth/access_token"))
        .and(body_string_contains("refresh_token=old_refresh"))
        .respond_with(reply)
        .expect(requests)
        .mount(&server)
        .await;
    server
}

fn error_reply(status: u16, body: Value) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(body)
}

fn expired() -> Option<Tokens> {
    Some(pair("old", NOW - 1))
}

#[tokio::test]
async fn signed_out_has_no_token() {
    let server = server(0, new_pair_reply()).await;
    let (session, _) = session(&server, None);
    assert_eq!(session.token(NOW).await, Ok(None));
}

#[tokio::test]
async fn fresh_token_is_returned_without_a_request() {
    let server = server(0, new_pair_reply()).await;
    let (session, _) = session(&server, Some(pair("old", NOW + 301)));
    assert_eq!(session.token(NOW).await, Ok(Some("old_access".into())));
}

#[tokio::test]
async fn refreshes_within_five_minutes_of_expiry() {
    let server = server(1, new_pair_reply()).await;
    let (session, _) = session(&server, Some(pair("old", NOW + 300)));
    assert_eq!(session.token(NOW).await, Ok(Some("new_access".into())));
}

#[tokio::test]
async fn concurrent_callers_refresh_once() {
    let server = server(1, new_pair_reply().set_delay(Duration::from_millis(100))).await;
    let (session, _) = session(&server, expired());
    let (a, b) = tokio::join!(session.token(NOW), session.token(NOW));
    assert_eq!(a, Ok(Some("new_access".into())));
    assert_eq!(b, Ok(Some("new_access".into())));
}

#[tokio::test]
async fn saves_before_returning() {
    let server = server(1, new_pair_reply()).await;
    let (session, store) = session(&server, expired());
    session.token(NOW).await.unwrap();
    let saved = store.tokens.lock().unwrap().clone().unwrap();
    assert_eq!(saved.access_token, "new_access");
    assert_eq!(saved.refresh_token, "new_refresh");
    assert_eq!(saved.expires_at, NOW + 28800);
}

#[tokio::test]
async fn rejected_refresh_clears_and_fails() {
    let reply = error_reply(200, json!({"error": "bad_refresh_token"}));
    let server = server(1, reply).await;
    let (session, store) = session(&server, expired());
    assert_eq!(session.token(NOW).await, Err(AuthError::RefreshFailed));
    assert_eq!(store.access(), None);
    assert_eq!(session.token(NOW).await, Ok(None));
}

#[tokio::test]
async fn network_error_keeps_tokens() {
    let server = server(1, error_reply(503, json!({}))).await;
    let (session, store) = session(&server, expired());
    assert!(matches!(
        session.token(NOW).await,
        Err(AuthError::Network(_))
    ));
    assert_eq!(store.access(), Some("old_access".into()));
}

#[tokio::test]
async fn unexpected_answer_keeps_tokens() {
    // A captive portal answers with its own page.
    let reply = ResponseTemplate::new(200).set_body_string("<html>Log in to Wi-Fi</html>");
    let server = server(1, reply).await;
    let (session, store) = session(&server, expired());
    assert!(matches!(session.token(NOW).await, Err(AuthError::Bad(_))));
    assert_eq!(store.access(), Some("old_access".into()));
}

#[tokio::test]
async fn unreadable_store_is_an_error_and_is_left_alone() {
    let server = server(0, new_pair_reply()).await;
    let (session, store) = session(&server, expired());
    store.fail_load.store(true, Ordering::SeqCst);
    assert!(matches!(session.token(NOW).await, Err(AuthError::Bad(_))));
    assert_eq!(store.access(), Some("old_access".into()));
}

#[tokio::test]
async fn unsaved_pair_is_used_and_saved_later() {
    let server = server(1, new_pair_reply()).await;
    let (session, store) = session(&server, expired());
    store.fail_save.store(true, Ordering::SeqCst);
    assert_eq!(session.token(NOW).await, Ok(Some("new_access".into())));
    // The store still holds the dead pair; it must not be refreshed again.
    assert_eq!(session.token(NOW).await, Ok(Some("new_access".into())));
    store.fail_save.store(false, Ordering::SeqCst);
    assert_eq!(session.token(NOW).await, Ok(Some("new_access".into())));
    assert_eq!(store.access(), Some("new_access".into()));
}

#[tokio::test]
async fn sign_in_and_out_update_the_store() {
    let server = server(0, new_pair_reply()).await;
    let (session, store) = session(&server, None);
    assert_eq!(session.sign_in(&pair("mine", NOW + 1000)), Ok(()));
    assert_eq!(store.access(), Some("mine_access".into()));
    assert_eq!(session.token(NOW).await, Ok(Some("mine_access".into())));
    assert_eq!(session.sign_out(), Ok(()));
    assert_eq!(store.access(), None);
    assert_eq!(session.token(NOW).await, Ok(None));
}

#[tokio::test]
async fn sign_in_works_when_the_store_does_not() {
    let server = server(0, new_pair_reply()).await;
    let (session, store) = session(&server, None);
    store.fail_save.store(true, Ordering::SeqCst);
    assert_eq!(
        session.sign_in(&pair("mine", NOW + 1000)),
        Err("locked".into())
    );
    assert_eq!(session.token(NOW).await, Ok(Some("mine_access".into())));
}

#[tokio::test]
async fn sign_out_holds_when_the_store_cannot_be_cleared() {
    let server = server(0, new_pair_reply()).await;
    let (session, store) = session(&server, Some(pair("old", NOW + 1000)));
    store.fail_clear.store(true, Ordering::SeqCst);
    assert_eq!(session.sign_out(), Err("locked".into()));
    assert_eq!(session.token(NOW).await, Ok(None));
    store.fail_clear.store(false, Ordering::SeqCst);
    assert_eq!(session.token(NOW).await, Ok(None));
    assert_eq!(store.access(), None);
}

/// Runs `act` while a refresh is waiting for its answer.
async fn during_refresh(
    reply: ResponseTemplate,
    act: impl FnOnce(&Session),
) -> (Result<Option<String>, AuthError>, Arc<Memory>) {
    let server = server(1, reply.set_delay(Duration::from_millis(300))).await;
    let (session, store) = session(&server, expired());
    let (token, ()) = tokio::join!(session.token(NOW), async {
        while server.received_requests().await.unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        act(&session);
    });
    (token, store)
}

#[tokio::test]
async fn sign_out_during_a_refresh_stays_signed_out() {
    let (token, store) = during_refresh(new_pair_reply(), |s| s.sign_out().unwrap()).await;
    assert_eq!(token, Ok(None));
    assert_eq!(store.access(), None);
}

#[tokio::test]
async fn sign_in_during_a_rejected_refresh_is_kept() {
    let reply = error_reply(200, json!({"error": "bad_refresh_token"}));
    let (token, store) =
        during_refresh(reply, |s| s.sign_in(&pair("mine", NOW + 1000)).unwrap()).await;
    assert_eq!(token, Ok(Some("mine_access".into())));
    assert_eq!(store.access(), Some("mine_access".into()));
}

#[tokio::test]
async fn a_dropped_caller_does_not_lose_the_new_pair() {
    let server = server(1, new_pair_reply().set_delay(Duration::from_millis(300))).await;
    let (session, store) = session(&server, expired());
    tokio::select! {
        _ = session.token(NOW) => panic!("answered before it was dropped"),
        () = async {
            while server.received_requests().await.unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        } => {}
    }
    // The next caller waits for the abandoned refresh and uses its result.
    assert_eq!(session.token(NOW).await, Ok(Some("new_access".into())));
    assert_eq!(store.access(), Some("new_access".into()));
}

/// A server that finds the old refresh token used, after `meanwhile`.
async fn used_by_another(meanwhile: impl Fn() + Send + Sync + 'static) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("refresh_token=old_refresh"))
        .respond_with(move |_: &Request| {
            meanwhile();
            error_reply(200, json!({"error": "bad_refresh_token"}))
        })
        .expect(1)
        .mount(&server)
        .await;
    server
}

/// The session of a second copy of the app, with the same store.
fn sharing(server: &MockServer, store: &Arc<Memory>) -> Session {
    let ep = Endpoints {
        web: server.uri(),
        api: server.uri(),
    };
    Session::new(ep, "cid", store.clone())
}

#[tokio::test]
async fn a_pair_saved_by_another_copy_of_the_app_is_used() {
    let store = Arc::new(Memory::default());
    store.save(&pair("old", NOW - 1)).unwrap();
    let other = store.clone();
    let server = used_by_another(move || other.save(&pair("theirs", NOW + 1000)).unwrap()).await;

    let token = sharing(&server, &store).token(NOW).await;

    assert_eq!(token, Ok(Some("theirs_access".into())));
    assert_eq!(store.access(), Some("theirs_access".into()));
}

#[tokio::test]
async fn a_rejected_refresh_clears_nothing_it_cannot_check() {
    let store = Arc::new(Memory::default());
    store.save(&pair("old", NOW - 1)).unwrap();
    let locked = store.clone();
    let server = used_by_another(move || locked.fail_load.store(true, Ordering::SeqCst)).await;

    let token = sharing(&server, &store).token(NOW).await;

    assert!(matches!(token, Err(AuthError::Bad(_))), "{token:?}");
    assert_eq!(store.access(), Some("old_access".into()));
}
