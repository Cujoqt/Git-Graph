use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitgraph_core::auth::{Endpoints, Tokens};
use gitgraph_core::backend::*;
use gitgraph_core::session::TokenStore;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const NOW: u64 = 1_000_000;

#[derive(Default)]
struct Memory {
    tokens: Mutex<Option<Tokens>>,
    fail_load: AtomicBool,
    fail_save: AtomicBool,
    fail_clear: AtomicBool,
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

fn stored(expires_at: u64) -> Tokens {
    Tokens {
        access_token: "old_access".into(),
        refresh_token: "old_refresh".into(),
        expires_at,
    }
}

fn backend(server: &MockServer, tokens: Option<Tokens>) -> (Arc<Backend>, Arc<Memory>) {
    let store = Arc::new(Memory::default());
    *store.tokens.lock().unwrap() = tokens;
    let ep = Endpoints {
        web: server.uri(),
        api: server.uri(),
    };
    (Arc::new(Backend::new(ep, "cid", store.clone())), store)
}

async fn mock(server: &MockServer, verb: &str, at: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(at))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

async fn device_code(server: &MockServer, expires_in: u64) {
    let body = json!({
        "device_code": "dev", "user_code": "WDJB-MJHT",
        "verification_uri": "https://github.com/login/device",
        "expires_in": expires_in, "interval": 5
    });
    mock(server, "POST", "/login/device/code", 200, body).await;
}

/// Answers the token endpoint with `replies` in turn, then repeats the last.
async fn token_replies(server: &MockServer, replies: &[Value]) {
    for (i, reply) in replies.iter().enumerate() {
        let mock = Mock::given(method("POST"))
            .and(path("/login/oauth/access_token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(reply.clone()))
            .with_priority(i as u8 + 1);
        if i + 1 < replies.len() {
            mock.up_to_n_times(1).mount(server).await;
        } else {
            mock.mount(server).await;
        }
    }
}

fn pending() -> Value {
    json!({ "error": "authorization_pending" })
}

fn granted() -> Value {
    json!({ "access_token": "new_access", "refresh_token": "new_refresh", "expires_in": 28800 })
}

/// Waits on a fake clock and returns the pauses taken, in seconds.
async fn wait(backend: &Backend) -> (Result<(), Failure>, Vec<u64>) {
    let clock = AtomicU64::new(NOW);
    let pauses = Mutex::new(Vec::new());
    let result = backend
        .sign_in_wait_with(
            || clock.load(Ordering::SeqCst),
            |pause: Duration| {
                pauses.lock().unwrap().push(pause.as_secs());
                clock.fetch_add(pause.as_secs(), Ordering::SeqCst);
                std::future::ready(())
            },
        )
        .await;
    (result, pauses.into_inner().unwrap())
}

#[tokio::test]
async fn start_gives_the_code_and_address_only() {
    let server = MockServer::start().await;
    device_code(&server, 900).await;
    let (backend, _) = backend(&server, None);

    let prompt = backend.sign_in_start().await.unwrap();

    assert_eq!(
        serde_json::to_value(prompt).unwrap(),
        json!({ "userCode": "WDJB-MJHT", "verificationUri": "https://github.com/login/device" })
    );
}

#[tokio::test]
async fn wait_keeps_the_interval_slows_down_and_saves_the_tokens() {
    let server = MockServer::start().await;
    device_code(&server, 900).await;
    let slow = json!({ "error": "slow_down", "interval": 12 });
    token_replies(&server, &[pending(), slow, pending(), granted()]).await;
    let (backend, store) = backend(&server, None);
    backend.sign_in_start().await.unwrap();

    let (result, pauses) = wait(&backend).await;

    assert_eq!(result, Ok(()));
    assert_eq!(pauses, [5, 5, 12, 12]);
    let saved = store.tokens.lock().unwrap().clone().unwrap();
    assert_eq!(saved.access_token, "new_access");
}

#[tokio::test]
async fn wait_stops_when_the_code_runs_out() {
    let server = MockServer::start().await;
    device_code(&server, 12).await;
    token_replies(&server, &[pending()]).await;
    let (backend, _) = backend(&server, None);
    backend.sign_in_start().await.unwrap();

    let (result, pauses) = wait(&backend).await;

    assert_eq!(result, Err("expired"));
    assert_eq!(pauses, [5, 5, 5]);
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn wait_stops_when_the_user_cancels_on_github() {
    let server = MockServer::start().await;
    device_code(&server, 900).await;
    token_replies(&server, &[json!({ "error": "access_denied" })]).await;
    let (backend, _) = backend(&server, None);
    backend.sign_in_start().await.unwrap();

    assert_eq!(wait(&backend).await.0, Err("denied"));
}

#[tokio::test]
async fn wait_rides_out_a_failed_request() {
    let server = MockServer::start().await;
    device_code(&server, 900).await;
    Mock::given(path("/login/oauth/access_token"))
        .respond_with(ResponseTemplate::new(502))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    mock(&server, "POST", "/login/oauth/access_token", 200, granted()).await;
    let (backend, _) = backend(&server, None);
    backend.sign_in_start().await.unwrap();

    assert_eq!(wait(&backend).await.0, Ok(()));
}

#[tokio::test]
async fn a_keychain_that_refuses_the_new_tokens_is_reported() {
    let server = MockServer::start().await;
    device_code(&server, 900).await;
    token_replies(&server, &[granted()]).await;
    let (backend, store) = backend(&server, None);
    store.fail_save.store(true, Ordering::SeqCst);
    backend.sign_in_start().await.unwrap();

    assert_eq!(wait(&backend).await.0, Err("notSaved"));
    assert!(backend.signed_in(NOW).await);
}

#[tokio::test]
async fn cancel_and_restart_both_end_a_running_wait() {
    for restart in [false, true] {
        let server = MockServer::start().await;
        device_code(&server, 900).await;
        token_replies(&server, &[pending()]).await;
        let (backend, store) = backend(&server, None);
        backend.sign_in_start().await.unwrap();
        let waiting = tokio::spawn({
            let backend = backend.clone();
            async move {
                backend
                    .sign_in_wait_with(|| NOW, |_| std::future::pending::<()>())
                    .await
            }
        });
        tokio::task::yield_now().await;

        if restart {
            backend.sign_in_start().await.unwrap();
        } else {
            backend.sign_in_cancel();
        }

        let result = tokio::time::timeout(Duration::from_secs(5), waiting).await;
        assert_eq!(result.unwrap().unwrap(), Err("cancelled"));
        assert!(store.tokens.lock().unwrap().is_none());
    }
}

#[tokio::test]
async fn wait_without_a_code_is_cancelled() {
    let server = MockServer::start().await;
    let (backend, _) = backend(&server, None);

    assert_eq!(wait(&backend).await.0, Err("cancelled"));
}

#[tokio::test]
async fn signed_in_follows_the_stored_tokens() {
    let server = MockServer::start().await;
    assert!(!backend(&server, None).0.signed_in(NOW).await);
    assert!(
        backend(&server, Some(stored(NOW + 3600)))
            .0
            .signed_in(NOW)
            .await
    );

    // Expired and GitHub unreachable: the tokens are kept.
    mock(&server, "POST", "/login/oauth/access_token", 502, json!({})).await;
    assert!(backend(&server, Some(stored(NOW))).0.signed_in(NOW).await);

    server.reset().await;
    let dead = json!({ "error": "bad_refresh_token" });
    mock(&server, "POST", "/login/oauth/access_token", 200, dead).await;
    assert!(!backend(&server, Some(stored(NOW))).0.signed_in(NOW).await);
}

#[tokio::test]
async fn sign_out_reports_tokens_that_stayed_stored() {
    let server = MockServer::start().await;
    let (backend, store) = backend(&server, Some(stored(NOW + 3600)));
    store.fail_clear.store(true, Ordering::SeqCst);

    assert_eq!(backend.sign_out(), Err("notRemoved"));
    assert!(!backend.signed_in(NOW).await);
}

#[tokio::test]
async fn list_repos_maps_every_failure_to_a_fixed_word() {
    let server = MockServer::start().await;
    let at = "/user/installations";

    let empty = json!({ "installations": [] });
    mock(&server, "GET", at, 200, empty).await;
    let signed_in = || Some(stored(NOW + 3600));
    assert_eq!(
        backend(&server, signed_in()).0.list_repos(NOW).await,
        Ok(vec![])
    );
    assert_eq!(
        backend(&server, None).0.list_repos(NOW).await,
        Err("signedOut")
    );

    for (status, word) in [(500, "offline"), (429, "rateLimited"), (418, "failed")] {
        server.reset().await;
        mock(&server, "GET", at, status, json!({ "message": "secret" })).await;
        let result = backend(&server, signed_in()).0.list_repos(NOW).await;
        assert_eq!(result, Err(word));
    }
}

/// Answers the list request made with `access`, after `meanwhile`.
async fn listing(
    server: &MockServer,
    access: &str,
    status: u16,
    meanwhile: impl Fn() + Send + Sync + 'static,
) {
    Mock::given(method("GET"))
        .and(path("/user/installations"))
        .and(header("authorization", format!("Bearer {access}").as_str()))
        .respond_with(move |_: &Request| {
            meanwhile();
            ResponseTemplate::new(status).set_body_json(json!({ "installations": [] }))
        })
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_and_the_list_asked_for_again() {
    let server = MockServer::start().await;
    listing(&server, "old_access", 401, || {}).await;
    listing(&server, "new_access", 200, || {}).await;
    token_replies(&server, &[granted()]).await;
    let (backend, store) = backend(&server, Some(stored(NOW + 3600)));

    assert_eq!(backend.list_repos(NOW).await, Ok(vec![]));
    let saved = store.tokens.lock().unwrap().clone().unwrap();
    assert_eq!(saved.access_token, "new_access");
}

#[tokio::test]
async fn a_fresh_token_that_is_rejected_signs_out() {
    for (fail_clear, word) in [(false, "signedOut"), (true, "signedOutNotRemoved")] {
        let server = MockServer::start().await;
        listing(&server, "old_access", 401, || {}).await;
        listing(&server, "new_access", 401, || {}).await;
        token_replies(&server, &[granted()]).await;
        let (backend, store) = backend(&server, Some(stored(NOW + 3600)));
        store.fail_clear.store(fail_clear, Ordering::SeqCst);

        assert_eq!(backend.list_repos(NOW).await, Err(word));
        assert_eq!(store.tokens.lock().unwrap().is_some(), fail_clear);
        assert!(!backend.signed_in(NOW).await);
    }
}

#[tokio::test]
async fn a_rejected_token_that_cannot_be_refreshed() {
    let dead = json!({ "error": "bad_refresh_token" });
    for (status, reply, word, kept) in [
        (200, dead, "signedOut", false),
        (502, json!({}), "offline", true),
    ] {
        let server = MockServer::start().await;
        listing(&server, "old_access", 401, || {}).await;
        mock(&server, "POST", "/login/oauth/access_token", status, reply).await;
        let (backend, store) = backend(&server, Some(stored(NOW + 3600)));

        assert_eq!(backend.list_repos(NOW).await, Err(word));
        assert_eq!(store.tokens.lock().unwrap().is_some(), kept);
    }
}

#[tokio::test]
async fn signing_out_while_the_list_is_asked_for_is_signed_out() {
    for during in ["old_access", "new_access"] {
        let server = MockServer::start().await;
        let (backend, store) = backend(&server, Some(stored(NOW + 3600)));
        token_replies(&server, &[granted()]).await;
        let sign_out = move || store.clear().unwrap();
        if during == "old_access" {
            listing(&server, "old_access", 401, sign_out).await;
        } else {
            listing(&server, "old_access", 401, || {}).await;
            listing(&server, "new_access", 401, sign_out).await;
        }

        assert_eq!(backend.list_repos(NOW).await, Err("signedOut"), "{during}");
    }
}

#[tokio::test]
async fn a_newer_sign_in_outlives_the_rejected_token() {
    let server = MockServer::start().await;
    let (backend, store) = backend(&server, Some(stored(NOW + 3600)));
    token_replies(&server, &[granted()]).await;
    listing(&server, "old_access", 401, || {}).await;
    let newer = store.clone();
    listing(&server, "new_access", 401, move || {
        let tokens = Tokens {
            access_token: "newer_access".into(),
            ..stored(NOW + 3600)
        };
        newer.save(&tokens).unwrap();
    })
    .await;

    assert_eq!(backend.list_repos(NOW).await, Err("failed"));
    let kept = store.tokens.lock().unwrap().clone().unwrap();
    assert_eq!(kept.access_token, "newer_access");
}
