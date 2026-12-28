use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitgraph_core::auth::{Endpoints, Tokens};
use gitgraph_core::backend::Backend;
use gitgraph_core::github::Github;
use gitgraph_core::session::{Session, TokenStore};
use gitgraph_core::snapshot::Fetcher;
use gitgraph_core::sync::*;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const NOW: u64 = 1_000_000;

#[test]
fn normal_delay_is_10() {
    assert_eq!(next_delay(4990, NOW + 3000, 0, NOW), 10);
    assert_eq!(next_delay(500, NOW + 3000, 0, NOW), 10);
}

#[test]
fn low_budget_slows_to_60() {
    assert_eq!(next_delay(499, NOW + 3000, 0, NOW), 60);
}

#[test]
fn empty_budget_waits_for_reset() {
    assert_eq!(next_delay(0, NOW + 500, 0, NOW), 500);
    // A reset that has passed, or one a wrong clock puts days ahead.
    assert_eq!(next_delay(0, NOW - 500, 0, NOW), 10);
    assert_eq!(next_delay(0, NOW + 1_000_000, 0, NOW), 3600);
}

#[test]
fn failures_back_off() {
    assert_eq!(next_delay(u32::MAX, 0, 1, NOW), 20);
    assert_eq!(next_delay(u32::MAX, 0, 2, NOW), 40);
    assert_eq!(next_delay(u32::MAX, 0, 10, NOW), 300);
    assert_eq!(next_delay(u32::MAX, 0, u32::MAX, NOW), 300);
}

/// How long a wait of `secs` sleeps when each sleep moves the wall clock by
/// what `jump` makes of the time asked for.
async fn slept(secs: u64, jump: impl Fn(u64) -> i64) -> u64 {
    let clock = Mutex::new(NOW);
    let total = Mutex::new(0);
    let sleep = |d: Duration| {
        let mut clock = clock.lock().unwrap();
        *clock = clock.saturating_add_signed(jump(d.as_secs()));
        *total.lock().unwrap() += d.as_secs();
        std::future::ready(())
    };
    wait_for(secs, || *clock.lock().unwrap(), sleep).await;
    total.into_inner().unwrap()
}

#[tokio::test]
async fn a_wait_ends_on_time_after_sleep_or_a_clock_jump() {
    assert_eq!(slept(500, |d| d as i64).await, 500);
    // The machine slept: the wall clock is far ahead after one short sleep.
    assert!(slept(500, |_| 7200).await <= 10);
    // The clock was set back: the sleeps still add up to the wait.
    assert_eq!(slept(500, |_| -100).await, 500);
}

#[derive(Default)]
struct Memory(Mutex<Option<Tokens>>);

impl TokenStore for Memory {
    fn load(&self) -> Result<Option<Tokens>, String> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn save(&self, t: &Tokens) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(t.clone());
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

fn tokens(access: &str, expires_at: u64) -> Tokens {
    Tokens {
        access_token: access.into(),
        refresh_token: format!("{access}_refresh"),
        expires_at,
    }
}

fn endpoints(server: &MockServer) -> Endpoints {
    Endpoints {
        web: server.uri(),
        api: server.uri(),
    }
}

fn answer(commits: &[&str]) -> Value {
    let nodes: Vec<Value> = commits
        .iter()
        .map(|sha| {
            json!({
                "oid": sha, "messageHeadline": "Dot", "messageBody": "",
                "committedDate": "2026-12-28T09:00:00Z", "additions": 1, "deletions": 0,
                "changedFilesIfAvailable": 1, "author": null, "parents": { "nodes": [] }
            })
        })
        .collect();
    json!({ "data": {
        "rateLimit": { "cost": 4, "remaining": 4990, "resetAt": "2026-12-28T10:00:00Z" },
        "repository": {
            "defaultBranchRef": { "name": "main", "target": { "history": { "nodes": nodes } } },
            "pullRequests": { "totalCount": 0, "nodes": [] }
        }
    }})
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

/// The two REST calls a poll makes. GraphQL answers are mounted by each test.
async fn rest(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/repos/octo/graph"))
        .respond_with(ok(json!({ "default_branch": "main" })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/octo/graph/activity"))
        .respond_with(ok(json!([])))
        .mount(server)
        .await;
}

/// Answers the next `times` GraphQL requests, then lets later mocks answer.
async fn graphql(server: &MockServer, response: ResponseTemplate, priority: u8, times: u64) {
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(response)
        .with_priority(priority)
        .up_to_n_times(times)
        .mount(server)
        .await;
}

/// A running loop, held between polls.
struct Loop {
    events: mpsc::UnboundedReceiver<SyncEvent>,
    pauses: mpsc::UnboundedReceiver<(u64, oneshot::Sender<()>)>,
    store: Arc<Memory>,
    task: tokio::task::JoinHandle<()>,
}

/// What one poll emitted and how long the loop then wants to wait.
struct Turn {
    snapshot: Option<Vec<String>>,
    status: SyncStatus,
    wait: Option<(u64, oneshot::Sender<()>)>,
}

impl Loop {
    fn start(server: &MockServer, stored: Option<Tokens>) -> Self {
        let ep = endpoints(server);
        let store = Arc::new(Memory(Mutex::new(stored)));
        let session = Session::new(ep.clone(), "cid", store.clone());
        let mut fetcher = Fetcher::new(Github::new(ep));
        let (emit, events) = mpsc::unbounded_channel();
        let (pause, pauses) = mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            let clock = Mutex::new(NOW);
            run(
                &session,
                &mut fetcher,
                "octo",
                "graph",
                || *clock.lock().unwrap(),
                |secs| {
                    *clock.lock().unwrap() += secs;
                    let (go, gone) = oneshot::channel();
                    let _ = pause.send((secs, go));
                    async move {
                        let _ = gone.await;
                    }
                },
                |event| {
                    let _ = emit.send(event);
                },
            )
            .await;
        });
        Self {
            events,
            pauses,
            store,
            task,
        }
    }

    async fn turn(&mut self) -> Turn {
        let mut snapshot = None;
        let status = loop {
            match self.events.recv().await.expect("an event") {
                SyncEvent::Snapshot(s) => {
                    let commits = s.branches.iter().flat_map(|b| &b.commits);
                    snapshot = Some(commits.map(|c| c.sha.clone()).collect());
                }
                SyncEvent::Status(status) => break status,
            }
        };
        Turn {
            snapshot,
            status,
            wait: self.pauses.recv().await,
        }
    }
}

fn go(wait: Option<(u64, oneshot::Sender<()>)>) -> u64 {
    let (secs, go) = wait.expect("the loop should carry on");
    let _ = go.send(());
    secs
}

fn status(last_ok_at: Option<u64>, error: Option<SyncError>) -> SyncStatus {
    SyncStatus {
        owner: "octo".into(),
        name: "graph".into(),
        last_ok_at,
        error,
    }
}

fn signed_in() -> Option<Tokens> {
    Some(tokens("access", u64::MAX))
}

#[tokio::test]
async fn unchanged_snapshot_is_not_emitted() {
    let server = MockServer::start().await;
    rest(&server).await;
    graphql(&server, ok(answer(&["a"])), 1, 2).await;
    graphql(&server, ok(answer(&["b", "a"])), 2, u64::MAX).await;
    let mut running = Loop::start(&server, signed_in());

    let turn = running.turn().await;
    assert_eq!(turn.snapshot, Some(vec!["a".to_owned()]));
    assert_eq!(turn.status, status(Some(NOW), None));
    assert_eq!(go(turn.wait), 10);
    // Only `fetched_at` differs.
    let turn = running.turn().await;
    assert_eq!(turn.snapshot, None);
    assert_eq!(turn.status, status(Some(NOW + 10), None));
    go(turn.wait);
    let turn = running.turn().await;
    assert_eq!(turn.snapshot, Some(vec!["b".to_owned(), "a".to_owned()]));
}

/// A loop whose one GraphQL answer is `response` must say `error` and end.
async fn assert_stops(response: ResponseTemplate, error: SyncError) {
    let server = MockServer::start().await;
    rest(&server).await;
    graphql(&server, response, 1, u64::MAX).await;
    let mut running = Loop::start(&server, signed_in());

    let turn = running.turn().await;
    assert_eq!(turn.status, status(None, Some(error)));
    assert!(turn.wait.is_none(), "the loop should have stopped");
    running.task.await.unwrap();
}

#[tokio::test]
async fn not_found_reports_gone_and_stops() {
    assert_stops(ResponseTemplate::new(404), SyncError::Gone).await;
}

#[tokio::test]
async fn a_moved_repository_is_gone() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/repositories/1"))
        .mount(&server)
        .await;
    let mut running = Loop::start(&server, signed_in());

    let turn = running.turn().await;
    assert_eq!(turn.status, status(None, Some(SyncError::Gone)));
    assert!(turn.wait.is_none());
}

#[tokio::test]
async fn network_error_reports_offline_and_keeps_going() {
    let server = MockServer::start().await;
    rest(&server).await;
    graphql(&server, ok(answer(&["a"])), 1, 1).await;
    graphql(&server, ResponseTemplate::new(502), 2, 2).await;
    graphql(&server, ok(answer(&["a"])), 3, u64::MAX).await;
    let mut running = Loop::start(&server, signed_in());

    go(running.turn().await.wait);
    for delay in [20, 40] {
        let turn = running.turn().await;
        assert_eq!(turn.status, status(Some(NOW), Some(SyncError::Offline)));
        assert_eq!(go(turn.wait), delay);
    }
    // Back again: the same graph is not sent twice.
    let turn = running.turn().await;
    assert_eq!(turn.snapshot, None);
    assert_eq!(turn.status, status(Some(NOW + 70), None));
    assert_eq!(go(turn.wait), 10);
}

#[tokio::test]
async fn an_odd_answer_waits_at_least_a_minute() {
    let server = MockServer::start().await;
    rest(&server).await;
    graphql(&server, ResponseTemplate::new(418), 1, u64::MAX).await;
    let mut running = Loop::start(&server, signed_in());

    let turn = running.turn().await;
    assert_eq!(turn.status, status(None, Some(SyncError::Failed)));
    assert_eq!(go(turn.wait), 60);
    let turn = running.turn().await;
    assert_eq!(go(turn.wait), 60);
}

#[tokio::test]
async fn a_rate_limit_waits_it_out() {
    let server = MockServer::start().await;
    rest(&server).await;
    let limited = ResponseTemplate::new(429).insert_header("retry-after", "1");
    graphql(&server, limited, 1, u64::MAX).await;
    let mut running = Loop::start(&server, signed_in());

    let turn = running.turn().await;
    assert_eq!(turn.status, status(None, Some(SyncError::RateLimited)));
    // The wait is measured against the loop's clock, which is far behind the
    // one the reset time was made with, so it is capped.
    assert_eq!(go(turn.wait), 3600);
}

#[tokio::test]
async fn no_tokens_is_signed_out() {
    let server = MockServer::start().await;
    let mut running = Loop::start(&server, None);

    let turn = running.turn().await;
    assert_eq!(turn.status, status(None, Some(SyncError::SignedOut)));
    assert!(turn.wait.is_none());
}

async fn token_endpoint(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/login/oauth/access_token"))
        .respond_with(response)
        .mount(server)
        .await;
}

fn new_tokens() -> ResponseTemplate {
    ok(json!({ "access_token": "new", "refresh_token": "new_refresh", "expires_in": 28800 }))
}

#[tokio::test]
async fn a_dead_refresh_token_is_signed_out() {
    let server = MockServer::start().await;
    token_endpoint(&server, ok(json!({ "error": "bad_refresh_token" }))).await;
    let mut running = Loop::start(&server, Some(tokens("old", 0)));

    let turn = running.turn().await;
    assert_eq!(turn.status, status(None, Some(SyncError::SignedOut)));
    assert!(turn.wait.is_none());
}

#[tokio::test]
async fn a_failed_refresh_keeps_the_tokens_and_tries_again() {
    for (response, error) in [
        (ResponseTemplate::new(503), SyncError::Offline),
        (ok(json!({ "error": "something_new" })), SyncError::Failed),
    ] {
        let server = MockServer::start().await;
        token_endpoint(&server, response).await;
        let mut running = Loop::start(&server, Some(tokens("old", 0)));

        let turn = running.turn().await;
        assert_eq!(turn.status, status(None, Some(error)));
        assert_eq!(go(turn.wait), 20);
        assert!(running.store.load().unwrap().is_some());
    }
}

struct Locked;

impl TokenStore for Locked {
    fn load(&self) -> Result<Option<Tokens>, String> {
        Err("locked".into())
    }

    fn save(&self, _: &Tokens) -> Result<(), String> {
        Err("locked".into())
    }

    fn clear(&self) -> Result<(), String> {
        Err("locked".into())
    }
}

#[tokio::test]
async fn a_locked_keychain_is_not_offline() {
    let server = MockServer::start().await;
    let backend = Backend::new(endpoints(&server), "cid", Arc::new(Locked));
    let (emit, mut events) = mpsc::unbounded_channel();

    backend.watch("octo".into(), "graph".into(), move |event| {
        let _ = emit.send(event);
    });

    let Some(SyncEvent::Status(seen)) = events.recv().await else {
        panic!("a status should come first");
    };
    assert_eq!(seen, status(None, Some(SyncError::Failed)));
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_once() {
    let server = MockServer::start().await;
    token_endpoint(&server, new_tokens()).await;
    rest(&server).await;
    // A token that looks current, say after the clock was set back.
    graphql(&server, ResponseTemplate::new(401), 1, 1).await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(header("authorization", "Bearer new"))
        .respond_with(ok(answer(&["a"])))
        .with_priority(2)
        .mount(&server)
        .await;
    let mut running = Loop::start(&server, signed_in());

    let turn = running.turn().await;
    assert_eq!(turn.status, status(Some(NOW), None));
    assert_eq!(running.store.load().unwrap().unwrap().access_token, "new");
}

#[tokio::test]
async fn a_rejected_fresh_token_is_signed_out() {
    let server = MockServer::start().await;
    token_endpoint(&server, new_tokens()).await;
    rest(&server).await;
    graphql(&server, ResponseTemplate::new(401), 1, u64::MAX).await;
    let mut running = Loop::start(&server, signed_in());

    let turn = running.turn().await;
    assert_eq!(turn.status, status(None, Some(SyncError::SignedOut)));
    assert!(turn.wait.is_none());
    assert!(running.store.load().unwrap().is_none());
}

#[test]
fn events_reach_the_web_view_in_its_words() {
    let sent = serde_json::to_value(status(Some(5), Some(SyncError::RateLimited))).unwrap();
    assert_eq!(
        sent,
        json!({ "owner": "octo", "name": "graph", "lastOkAt": 5, "error": "rateLimited" })
    );
    let sent = serde_json::to_value(SyncError::Failed).unwrap();
    assert_eq!(sent, "failed");
    let sent = serde_json::to_value(status(None, Some(SyncError::SignedOut))).unwrap();
    assert_eq!(
        sent,
        json!({ "owner": "octo", "name": "graph", "lastOkAt": null, "error": "signedOut" })
    );
}

/// Events from a watch, each marked with the watch it came from.
type Seen = Arc<Mutex<Vec<&'static str>>>;

fn record(seen: &Seen, mark: &'static str) -> impl Fn(SyncEvent) + Send + Sync + 'static {
    let seen = seen.clone();
    move |_| seen.lock().unwrap().push(mark)
}

/// A server whose GraphQL answer is slow enough to overtake.
async fn slow_server() -> MockServer {
    let server = MockServer::start().await;
    rest(&server).await;
    let slow = ok(answer(&["a"])).set_delay(Duration::from_millis(300));
    graphql(&server, slow, 1, u64::MAX).await;
    server
}

async fn until_asked(server: &MockServer) {
    until_requested(server, "/graphql").await;
}

async fn until_requested(server: &MockServer, at: &str) {
    loop {
        let requests = server.received_requests().await.unwrap();
        if requests.iter().any(|r| r.url.path() == at) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(600)).await;
}

fn backend(server: &MockServer) -> Backend {
    let store = Arc::new(Memory(Mutex::new(signed_in())));
    Backend::new(endpoints(server), "cid", store)
}

#[tokio::test]
async fn a_replaced_watch_never_emits_again() {
    let server = slow_server().await;
    let backend = backend(&server);
    let seen = Seen::default();

    backend.watch("octo".into(), "graph".into(), record(&seen, "first"));
    until_asked(&server).await;
    backend.watch("octo".into(), "graph".into(), record(&seen, "second"));
    settle().await;

    // One snapshot and one status, both from the second.
    assert_eq!(*seen.lock().unwrap(), ["second", "second"]);
}

#[tokio::test]
async fn unwatching_and_signing_out_stop_the_watch() {
    for sign_out in [false, true] {
        let server = slow_server().await;
        let backend = backend(&server);
        let seen = Seen::default();

        backend.watch("octo".into(), "graph".into(), record(&seen, "late"));
        until_asked(&server).await;
        if sign_out {
            backend.sign_out().unwrap();
        } else {
            backend.unwatch();
        }
        settle().await;

        assert!(seen.lock().unwrap().is_empty());
    }
}

/// Lists repositories while a watch runs, the list request being rejected.
/// `meanwhile` acts on the store while that request is on its way.
async fn rejected_listing(
    meanwhile: impl FnOnce(&Memory),
) -> (Result<(), &'static str>, Arc<Memory>, Vec<&'static str>) {
    let server = slow_server().await;
    let rejected = ResponseTemplate::new(401).set_delay(Duration::from_millis(100));
    Mock::given(method("GET"))
        .and(path("/user/installations"))
        .respond_with(rejected)
        .mount(&server)
        .await;
    let store = Arc::new(Memory(Mutex::new(signed_in())));
    let backend = Arc::new(Backend::new(endpoints(&server), "cid", store.clone()));
    let seen = Seen::default();
    backend.watch("octo".into(), "graph".into(), record(&seen, "watch"));
    until_asked(&server).await;

    let listing = tokio::spawn({
        let backend = backend.clone();
        async move { backend.list_repos(NOW).await.map(drop) }
    });
    until_requested(&server, "/user/installations").await;
    meanwhile(&store);
    let listed = listing.await.unwrap();
    settle().await;
    let seen = seen.lock().unwrap().clone();
    (listed, store, seen)
}

#[tokio::test]
async fn a_rejected_listing_signs_out_and_stops_the_watch() {
    let (listed, store, seen) = rejected_listing(|_| {}).await;

    assert_eq!(listed, Err("signedOut"));
    assert!(store.load().unwrap().is_none());
    assert!(seen.is_empty());
}

#[tokio::test]
async fn a_listing_with_an_outdated_token_leaves_the_newer_sign_in_alone() {
    let newer = |store: &Memory| store.save(&tokens("newer", u64::MAX)).unwrap();
    let (listed, store, seen) = rejected_listing(newer).await;

    assert_eq!(listed, Err("failed"));
    assert_eq!(store.load().unwrap().unwrap().access_token, "newer");
    assert_eq!(seen, ["watch", "watch"]);
}
