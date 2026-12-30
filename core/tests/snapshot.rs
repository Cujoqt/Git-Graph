use gitgraph_core::auth::Endpoints;
use gitgraph_core::github::{Github, GithubError};
use gitgraph_core::snapshot::{ActivityKind, Checks, Fetched, Fetcher, SentBack, Snapshot};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "ghu_secret_token";
const NOW: u64 = 1_798_452_000;
/// 2026-12-28T10:00:00Z.
const RESET_AT: u64 = 1_798_452_000;
const ACTIVITY: &str = "/repos/octo/graph/activity";

fn fetcher(server: &MockServer) -> Fetcher {
    Fetcher::new(Github::new(Endpoints {
        web: server.uri(),
        api: server.uri(),
    }))
}

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn activity_fixture() -> Value {
    fixture(include_str!("fixtures/activity.json"))
}

fn snapshot_fixture() -> Value {
    fixture(include_str!("fixtures/snapshot.json"))
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn repository(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/repos/octo/graph"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(ok(fixture(include_str!("fixtures/repository.json"))))
        .mount(server)
        .await;
}

async fn activity(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(ACTIVITY))
        .and(query_param("per_page", "100"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn graphql(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn server_with(activity_list: ResponseTemplate, answer: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    repository(&server).await;
    activity(&server, activity_list).await;
    graphql(&server, answer).await;
    server
}

async fn fetch(fetcher: &mut Fetcher) -> Result<Fetched, GithubError> {
    fetcher.fetch(TOKEN, "octo", "graph", NOW).await
}

/// The body of each GraphQL request the server got.
async fn queries(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/graphql")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

/// The branches whose history a query asked for, the default aside.
fn asked_for(query: &Value) -> Vec<String> {
    let variables = query["variables"].as_object().unwrap();
    (0..)
        .map_while(|i| variables.get(&format!("b{i}")))
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn parses_branches_pulls_and_activity() {
    let server = server_with(ok(activity_fixture()), ok(snapshot_fixture())).await;

    let fetched = fetch(&mut fetcher(&server)).await.unwrap();

    assert_eq!(fetched.cost, 4);
    assert_eq!(fetched.remaining, 4990);
    assert_eq!(fetched.reset_at, RESET_AT);
    let snapshot = fetched.snapshot;
    assert_eq!(snapshot.owner, "octo");
    assert_eq!(snapshot.name, "graph");
    assert_eq!(snapshot.default_branch, "main");
    assert_eq!(snapshot.fetched_at, NOW);

    let names: Vec<_> = snapshot.branches.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["main", "feature/dots"]);
    let merge = &snapshot.branches[0].commits[0];
    assert_eq!(merge.sha, "a1a1a1");
    assert_eq!(merge.title, "Merge the dots");
    assert_eq!(merge.body, "A longer note.");
    assert_eq!(merge.author, "octo");
    assert_eq!(
        merge.avatar_url.as_deref(),
        Some("https://avatars.githubusercontent.com/u/1")
    );
    assert_eq!(merge.at, "2026-12-28T09:00:00Z");
    assert_eq!(merge.parents, ["a0a0a0", "c0c0c0"]);
    assert_eq!(
        (merge.additions, merge.deletions, merge.changed_files),
        (12, 3, 2)
    );
    // No GitHub account for the author, and no file count.
    let start = &snapshot.branches[0].commits[1];
    assert_eq!(start.author, "Someone Offline");
    assert_eq!(start.changed_files, 0);

    // The query asks for a page of them.
    assert_eq!(snapshot.pull_count, 57);
    assert_eq!(snapshot.pulls.len(), 2);
    let pull = &snapshot.pulls[0];
    assert_eq!(pull.number, 7);
    assert_eq!(pull.title, "Add dots");
    assert_eq!(pull.body, "Dots, at last.");
    assert_eq!(pull.author, "mona");
    assert_eq!(pull.head_branch, "feature/dots");
    assert_eq!(pull.head_owner, "octo");
    assert!(!pull.from_fork);
    assert_eq!(pull.head_sha, "f1f1f1");
    assert_eq!(pull.created_at, "2026-12-27T12:00:00Z");
    assert_eq!(pull.commit_count, 14);
    assert_eq!(
        pull.checks,
        Checks {
            passed: 4,
            failed: 3,
            total: 9
        }
    );
    assert_eq!(pull.files.len(), 1);
    assert_eq!(pull.files[0].path, "src/dots.ts");
    assert_eq!((pull.files[0].additions, pull.files[0].deletions), (10, 2));
    assert_eq!(
        pull.sent_back,
        Some(SentBack {
            by: "octo".into(),
            at: "2026-12-28T09:40:00Z".into()
        })
    );
    // Newest first, like a branch.
    let shas: Vec<_> = pull.commits.iter().map(|c| c.sha.as_str()).collect();
    assert_eq!(shas, ["f1f1f1", "f0f0f0"]);

    let kinds: Vec<_> = snapshot.activity.iter().map(|a| a.kind).collect();
    assert_eq!(
        kinds,
        [
            ActivityKind::Push,
            ActivityKind::PrMerge,
            ActivityKind::BranchDeletion
        ]
    );
    let push = &snapshot.activity[0];
    assert_eq!(push.id, 9_000_000_003);
    assert_eq!(push.branch, "feature/dots");
    assert_eq!(push.actor, "octo");
    assert_eq!(push.after, "f1f1f1");
    assert_eq!(push.at, "2026-12-28T09:30:00Z");
    assert_eq!(snapshot.activity[1].actor, "ghost");
}

#[tokio::test]
async fn crosses_to_the_web_view_in_camel_case() {
    let server = server_with(ok(activity_fixture()), ok(snapshot_fixture())).await;

    let fetched = fetch(&mut fetcher(&server)).await.unwrap();
    let value = serde_json::to_value(&fetched).unwrap();

    assert_eq!(value["resetAt"], RESET_AT);
    let snapshot = &value["snapshot"];
    assert_eq!(snapshot["defaultBranch"], "main");
    assert_eq!(snapshot["fetchedAt"], NOW);
    assert_eq!(snapshot["pullCount"], 57);
    assert!(snapshot["branches"][0]["commits"][0]["changedFiles"].is_u64());
    assert!(snapshot["branches"][0]["commits"][0]["avatarUrl"].is_string());
    for key in [
        "headBranch",
        "headOwner",
        "fromFork",
        "headSha",
        "commitCount",
    ] {
        assert!(!snapshot["pulls"][0][key].is_null(), "{key}");
    }
    assert_eq!(snapshot["pulls"][0]["sentBack"]["by"], "octo");
    assert_eq!(snapshot["pulls"][0]["createdAt"], "2026-12-27T12:00:00Z");
    assert_eq!(snapshot["activity"][1]["kind"], "pr_merge");
}

#[tokio::test]
async fn unchanged_activity_uses_the_etag() {
    let server = MockServer::start().await;
    repository(&server).await;
    graphql(&server, ok(snapshot_fixture())).await;
    Mock::given(method("GET"))
        .and(path(ACTIVITY))
        .and(header("if-none-match", "W/\"one\""))
        .respond_with(ResponseTemplate::new(304))
        .expect(1)
        .mount(&server)
        .await;
    activity(
        &server,
        ok(activity_fixture()).insert_header("etag", "W/\"one\""),
    )
    .await;
    let mut fetcher = fetcher(&server);

    let first = fetch(&mut fetcher).await.unwrap().snapshot;
    let second = fetch(&mut fetcher).await.unwrap().snapshot;

    assert_eq!(second.activity, first.activity);
    assert_eq!(second.activity.len(), 3);
    let asked = queries(&server).await;
    assert_eq!(asked_for(&asked[1]), asked_for(&asked[0]));
}

#[tokio::test]
async fn each_repository_has_its_own_etag() {
    let server = server_with(
        ok(activity_fixture()).insert_header("etag", "W/\"one\""),
        ok(snapshot_fixture()),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/repos/octo/other"))
        .respond_with(ok(json!({ "default_branch": "main" })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/octo/other/activity"))
        .respond_with(ok(json!([])))
        .mount(&server)
        .await;
    let mut fetcher = fetcher(&server);

    fetch(&mut fetcher).await.unwrap();
    let other = fetcher.fetch(TOKEN, "octo", "other", NOW).await.unwrap();

    assert_eq!(other.snapshot.activity, vec![]);
    let requests = server.received_requests().await.unwrap();
    let conditional = requests
        .iter()
        .filter(|r| r.headers.contains_key("if-none-match"))
        .count();
    assert_eq!(conditional, 0);
}

#[tokio::test]
async fn fork_pull_request_is_marked() {
    let server = server_with(ok(activity_fixture()), ok(snapshot_fixture())).await;

    let snapshot = fetch(&mut fetcher(&server)).await.unwrap().snapshot;

    let fork = &snapshot.pulls[1];
    assert!(fork.from_fork);
    assert_eq!(fork.head_owner, "someone");
    assert_eq!(fork.head_branch, "main");
    assert_eq!(fork.author, "ghost");
    assert_eq!(fork.checks, Checks::default());
    assert_eq!(fork.files, vec![]);
    assert_eq!(fork.sent_back, None);
    // Our `main` is untouched and no second one appears.
    let names: Vec<_> = snapshot.branches.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["main", "feature/dots"]);
    assert!(
        snapshot.branches[0]
            .commits
            .iter()
            .all(|c| c.sha != "e1e1e1")
    );
}

#[tokio::test]
async fn empty_repository_is_an_empty_snapshot() {
    let server = server_with(
        ok(json!([])),
        ok(fixture(include_str!("fixtures/empty.json"))),
    )
    .await;

    let snapshot = fetch(&mut fetcher(&server)).await.unwrap().snapshot;

    assert_eq!(snapshot.branches, vec![]);
    assert_eq!(snapshot.pulls, vec![]);
    assert_eq!(snapshot.activity, vec![]);
}

#[tokio::test]
async fn queries_only_lane_candidates() {
    let push = |id: u64, branch: &str, kind: &str| {
        json!({
            "id": id,
            "after": "abc",
            "ref": format!("refs/heads/{branch}"),
            "timestamp": "2026-12-28T09:00:00Z",
            "activity_type": kind,
            "actor": null,
        })
    };
    // Newest first: the default, a deleted branch, then 20 pushed ones.
    let mut list = vec![
        push(100, "main", "push"),
        push(99, "deleted", "branch_deletion"),
        push(98, "deleted", "push"),
        push(97, "branch-0", "force_push"),
    ];
    list.extend((0..20).map(|i| push(90 - i, &format!("branch-{i}"), "push")));
    let mut answer = snapshot_fixture();
    // A candidate that has gone since the activity was listed.
    answer["data"]["repository"]["b1"] = Value::Null;
    let server = server_with(ok(Value::Array(list)), ok(answer)).await;

    let snapshot = fetch(&mut fetcher(&server)).await.unwrap().snapshot;

    let asked = queries(&server).await;
    assert_eq!(asked.len(), 1);
    let wanted: Vec<_> = (0..6).map(|i| format!("refs/heads/branch-{i}")).collect();
    assert_eq!(asked_for(&asked[0]), wanted);
    let text = asked[0]["query"].as_str().unwrap();
    assert_eq!(text.matches("ref(qualifiedName:").count(), 6);
    // Branch names travel as variables, never inside the query.
    assert!(!text.contains("branch-"), "{text}");
    let names: Vec<_> = snapshot.branches.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["main", "branch-0"]);
}

#[tokio::test]
async fn refused_activity_leaves_the_list_empty() {
    for code in [403, 404, 409] {
        let server = server_with(ResponseTemplate::new(code), ok(snapshot_fixture())).await;

        let snapshot = fetch(&mut fetcher(&server)).await.unwrap().snapshot;

        assert_eq!(snapshot.activity, vec![], "{code}");
        assert_eq!(snapshot.pulls.len(), 2, "{code}");
        assert_eq!(snapshot.branches.len(), 1, "{code}");
    }
}

#[tokio::test]
async fn rate_limited_activity_is_an_error() {
    let limited = ResponseTemplate::new(403)
        .insert_header("x-ratelimit-remaining", "0")
        .insert_header("x-ratelimit-reset", "5000");
    let server = server_with(limited, ok(snapshot_fixture())).await;

    let error = fetch(&mut fetcher(&server)).await.unwrap_err();

    assert_eq!(error, GithubError::RateLimited { reset_at: 5000 });
}

async fn error_from(answer: ResponseTemplate) -> GithubError {
    let server = server_with(ok(json!([])), answer).await;
    fetch(&mut fetcher(&server)).await.unwrap_err()
}

fn graphql_error(kind: &str, path: Value) -> Value {
    json!({ "type": kind, "path": path, "message": "leaked body" })
}

/// The snapshot fixture as GitHub sends it when some fields cannot be resolved.
fn partial(errors: Vec<Value>, change: impl FnOnce(&mut Value)) -> Value {
    let mut answer = snapshot_fixture();
    change(&mut answer["data"]["repository"]);
    answer["errors"] = Value::Array(errors);
    answer
}

async fn snapshot_from(answer: Value) -> Snapshot {
    let server = server_with(ok(activity_fixture()), ok(answer)).await;
    fetch(&mut fetcher(&server)).await.unwrap().snapshot
}

#[tokio::test]
async fn forbidden_checks_leave_the_rest_intact() {
    let path = json!([
        "repository",
        "pullRequests",
        "nodes",
        0,
        "head",
        "nodes",
        0,
        "commit",
        "statusCheckRollup"
    ]);
    let answer = partial(vec![graphql_error("FORBIDDEN", path)], |repo| {
        repo["pullRequests"]["nodes"][0]["head"]["nodes"][0]["commit"]["statusCheckRollup"] =
            Value::Null;
    });

    let snapshot = snapshot_from(answer).await;

    assert_eq!(snapshot.pulls[0].checks, Checks::default());
    assert_eq!(snapshot.pulls[0].files.len(), 1);
    assert_eq!(snapshot.pulls[0].commits.len(), 2);
    assert_eq!(snapshot.pulls.len(), 2);
    assert_eq!(snapshot.branches.len(), 2);
}

#[tokio::test]
async fn nested_not_found_still_gives_a_snapshot() {
    let path = json!([
        "repository",
        "pullRequests",
        "nodes",
        1,
        "headRepositoryOwner"
    ]);
    let answer = partial(vec![graphql_error("NOT_FOUND", path)], |repo| {
        repo["pullRequests"]["nodes"][1]["headRepositoryOwner"] = Value::Null;
    });

    let snapshot = snapshot_from(answer).await;

    // A deleted fork.
    assert!(snapshot.pulls[1].from_fork);
    assert_eq!(snapshot.pulls[1].head_owner, "ghost");
    assert_eq!(snapshot.branches.len(), 2);
}

#[tokio::test]
async fn an_error_about_a_whole_part_fails_the_query() {
    // What the snapshot would show instead is that nothing is there.
    for path in [
        json!(["repository", "pullRequests"]),
        json!(["repository", "pullRequests", "totalCount"]),
        json!(["repository", "pullRequests", "nodes"]),
        json!(["repository", "defaultBranchRef"]),
        json!(["repository", "defaultBranchRef", "target"]),
        json!(["repository", "defaultBranchRef", "target", "history"]),
        json!([
            "repository",
            "defaultBranchRef",
            "target",
            "history",
            "nodes"
        ]),
    ] {
        let answer = partial(vec![graphql_error("FORBIDDEN", path.clone())], |repo| {
            if path[1] == "pullRequests" {
                repo["pullRequests"]["nodes"] = Value::Null;
            } else {
                repo["defaultBranchRef"] = Value::Null;
            }
        });
        assert_eq!(
            error_from(ok(answer)).await,
            GithubError::Api("GraphQL query failed".into()),
            "{path}"
        );
    }
}

#[tokio::test]
async fn an_error_about_one_commit_or_branch_leaves_the_rest_intact() {
    let commit = json!([
        "repository",
        "defaultBranchRef",
        "target",
        "history",
        "nodes",
        0
    ]);
    let errors = vec![
        graphql_error("FORBIDDEN", commit),
        graphql_error("NOT_FOUND", json!(["repository", "b0"])),
    ];
    let answer = partial(errors, |repo| {
        repo["defaultBranchRef"]["target"]["history"]["nodes"][0] = Value::Null;
        repo["b0"] = Value::Null;
    });

    let snapshot = snapshot_from(answer).await;

    assert_eq!(snapshot.branches.len(), 1);
    assert_eq!(snapshot.branches[0].commits.len(), 1);
    assert_eq!(snapshot.pulls.len(), 2);
}

#[tokio::test]
async fn nulls_left_by_errors_are_accepted() {
    let answer = partial(vec![graphql_error("FORBIDDEN", json!(null))], |repo| {
        repo["defaultBranchRef"]["target"] = Value::Null;
        repo["b0"]["target"] = Value::Null;
        repo["pullRequests"]["nodes"][0]["commits"]["nodes"] = Value::Null;
        repo["pullRequests"]["nodes"][0]["head"]["nodes"] = Value::Null;
        repo["pullRequests"]["nodes"][0]["files"]["nodes"] = Value::Null;
        repo["pullRequests"]["nodes"][1] = Value::Null;
    });

    let snapshot = snapshot_from(answer).await;

    // The default branch stays; a branch with nothing to show does not.
    assert_eq!(snapshot.branches.len(), 1);
    assert_eq!(snapshot.branches[0].name, "main");
    assert_eq!(snapshot.branches[0].commits, vec![]);
    assert_eq!(snapshot.pulls.len(), 1);
    assert_eq!(snapshot.pulls[0].commits, vec![]);
    assert_eq!(snapshot.pulls[0].files, vec![]);
}

#[tokio::test]
async fn commit_without_an_author_is_a_ghost() {
    let mut answer = snapshot_fixture();
    answer["data"]["repository"]["defaultBranchRef"]["target"]["history"]["nodes"][0]["author"] =
        Value::Null;

    let snapshot = snapshot_from(answer).await;

    assert_eq!(snapshot.branches[0].commits[0].author, "ghost");
    assert_eq!(snapshot.branches[0].commits[0].avatar_url, None);
}

#[tokio::test]
async fn graphql_errors_are_mapped_without_quoting_them() {
    let errors = |kind: &str, path: Value| {
        ok(json!({
            "data": { "repository": null },
            "errors": [graphql_error(kind, path)],
        }))
    };
    let at_repository = || json!(["repository"]);
    assert_eq!(
        error_from(errors("NOT_FOUND", at_repository())).await,
        GithubError::NotFound
    );
    for (kind, path) in [
        ("FORBIDDEN", at_repository()),
        ("NOT_FOUND", json!(["repository", "ref"])),
        ("NOT_FOUND", json!(null)),
    ] {
        let other = error_from(errors(kind, path)).await;
        assert!(matches!(other, GithubError::Api(_)), "{other:?}");
        let shown = format!("{other} {other:?}");
        assert!(!shown.contains("leaked"), "{shown}");
    }
    // No repository and no reason is not proof that it is gone.
    let silent = error_from(ok(json!({
        "data": {
            "rateLimit": { "cost": 1, "remaining": 1, "resetAt": "2026-12-28T10:00:00Z" },
            "repository": null,
        },
    })))
    .await;
    assert!(matches!(silent, GithubError::Api(_)), "{silent:?}");
    assert_eq!(
        error_from(ResponseTemplate::new(401)).await,
        GithubError::Unauthorized
    );
    let garbled = error_from(ok(json!({ "data": "leaked body" }))).await;
    assert!(matches!(garbled, GithubError::Api(_)), "{garbled:?}");
}

#[tokio::test]
async fn rate_limits_win_over_partial_data() {
    let with = |kind: &str| ok(partial(vec![graphql_error(kind, json!(null))], |_| {}));
    let limited = GithubError::RateLimited { reset_at: 5000 };
    let by_type = with("RATE_LIMITED").insert_header("x-ratelimit-reset", "5000");
    assert_eq!(error_from(by_type).await, limited);
    let by_remaining = with("FORBIDDEN")
        .insert_header("x-ratelimit-remaining", "0")
        .insert_header("x-ratelimit-reset", "5000");
    assert_eq!(error_from(by_remaining).await, limited);
    let by_retry = error_from(with("FORBIDDEN").insert_header("retry-after", "30")).await;
    assert!(
        matches!(by_retry, GithubError::RateLimited { .. }),
        "{by_retry:?}"
    );
}
