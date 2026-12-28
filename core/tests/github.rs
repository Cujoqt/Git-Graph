use std::time::{SystemTime, UNIX_EPOCH};

use gitgraph_core::auth::Endpoints;
use gitgraph_core::github::{Github, GithubError, Repo};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "ghu_secret_token";

fn github(server: &MockServer) -> Github {
    Github::new(Endpoints {
        web: server.uri(),
        api: server.uri(),
    })
}

fn repo(name: &str, pushed_at: Option<&str>) -> Value {
    json!({
        "name": name,
        "owner": { "login": "octo" },
        "private": false,
        "default_branch": "main",
        "pushed_at": pushed_at,
    })
}

async fn installations(server: &MockServer, list: Value) {
    Mock::given(method("GET"))
        .and(path("/user/installations"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(header("user-agent", "Git-Graph"))
        .and(header("accept", "application/vnd.github+json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "installations": list })))
        .mount(server)
        .await;
}

async fn repositories(server: &MockServer, id: u64, page: u32, list: Vec<Value>) {
    Mock::given(method("GET"))
        .and(path(format!("/user/installations/{id}/repositories")))
        .and(query_param("per_page", "100"))
        .and(query_param("page", page.to_string()))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(header("user-agent", "Git-Graph"))
        .and(header("accept", "application/vnd.github+json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "repositories": list })))
        .expect(1)
        .mount(server)
        .await;
}

/// The error from `list_repos` when every request gets `response`.
async fn error_from(response: ResponseTemplate) -> GithubError {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(response)
        .mount(&server)
        .await;
    github(&server).list_repos(TOKEN).await.unwrap_err()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[tokio::test]
async fn lists_repos_from_every_installation() {
    let server = MockServer::start().await;
    installations(&server, json!([{ "id": 1 }, { "id": 2 }])).await;
    let first_page = (0..100)
        .map(|i| {
            repo(
                &format!("old-{i}"),
                Some(&format!("2020-01-01T00:{:02}:{:02}Z", i / 60, i % 60)),
            )
        })
        .collect();
    repositories(&server, 1, 1, first_page).await;
    repositories(
        &server,
        1,
        2,
        vec![repo("newest", Some("2026-12-28T09:00:00Z"))],
    )
    .await;
    repositories(
        &server,
        2,
        1,
        vec![
            repo("never-pushed", None),
            repo("middle", Some("2025-06-01T00:00:00Z")),
        ],
    )
    .await;

    let repos = github(&server).list_repos(TOKEN).await.unwrap();

    assert_eq!(repos.len(), 103);
    assert_eq!(
        repos[0],
        Repo {
            owner: "octo".into(),
            name: "newest".into(),
            private: false,
            default_branch: "main".into(),
            pushed_at: Some("2026-12-28T09:00:00Z".into()),
        }
    );
    assert_eq!(repos[1].name, "middle");
    assert_eq!(repos[2].name, "old-99");
    assert_eq!(repos[101].name, "old-0");
    assert_eq!(repos[102].name, "never-pushed");
}

#[tokio::test]
async fn no_installation_is_an_empty_list() {
    let server = MockServer::start().await;
    installations(&server, json!([])).await;

    assert_eq!(github(&server).list_repos(TOKEN).await.unwrap(), vec![]);
}

#[tokio::test]
async fn suspended_installations_are_skipped() {
    let server = MockServer::start().await;
    installations(
        &server,
        json!([{ "id": 1, "suspended_at": "2026-01-01T00:00:00Z" }, { "id": 2, "suspended_at": null }]),
    )
    .await;
    repositories(&server, 2, 1, vec![repo("kept", None)]).await;

    let repos = github(&server).list_repos(TOKEN).await.unwrap();

    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].name, "kept");
}

/// Lists two installations, the first of which answers `refusal`.
async fn list_beside(refusal: ResponseTemplate) -> Result<Vec<Repo>, GithubError> {
    let server = MockServer::start().await;
    installations(&server, json!([{ "id": 1 }, { "id": 2 }])).await;
    Mock::given(method("GET"))
        .and(path("/user/installations/1/repositories"))
        .respond_with(refusal)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/user/installations/2/repositories"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "repositories": [repo("kept", None)] })),
        )
        .mount(&server)
        .await;
    github(&server).list_repos(TOKEN).await
}

#[tokio::test]
async fn an_installation_that_refuses_does_not_hide_the_others() {
    for code in [403, 404] {
        let repos = list_beside(ResponseTemplate::new(code)).await.unwrap();
        assert_eq!(repos.len(), 1, "{code}");
        assert_eq!(repos[0].name, "kept", "{code}");
    }
}

#[tokio::test]
async fn other_errors_from_an_installation_fail_the_list() {
    let limited = ResponseTemplate::new(403)
        .insert_header("x-ratelimit-remaining", "0")
        .insert_header("x-ratelimit-reset", "5000");
    for (answer, error) in [
        (ResponseTemplate::new(401), GithubError::Unauthorized),
        (limited, GithubError::RateLimited { reset_at: 5000 }),
        (
            ResponseTemplate::new(502),
            GithubError::Network("HTTP 502".into()),
        ),
        (
            ResponseTemplate::new(422),
            GithubError::Api("HTTP 422".into()),
        ),
    ] {
        assert_eq!(list_beside(answer).await, Err(error));
    }
}

#[test]
fn repo_crosses_to_the_web_view_in_camel_case() {
    let repo = Repo {
        owner: "octo".into(),
        name: "a".into(),
        private: true,
        default_branch: "main".into(),
        pushed_at: None,
    };

    assert_eq!(
        serde_json::to_value(repo).unwrap(),
        json!({
            "owner": "octo",
            "name": "a",
            "private": true,
            "defaultBranch": "main",
            "pushedAt": null,
        })
    );
}

#[tokio::test]
async fn status_maps_to_errors() {
    let status = |code| ResponseTemplate::new(code);
    assert_eq!(error_from(status(401)).await, GithubError::Unauthorized);
    assert_eq!(error_from(status(404)).await, GithubError::NotFound);
    for code in [403, 429] {
        let limited = status(code)
            .insert_header("x-ratelimit-remaining", "0")
            .insert_header("x-ratelimit-reset", "5000");
        assert_eq!(
            error_from(limited).await,
            GithubError::RateLimited { reset_at: 5000 }
        );
    }
    // A 403 with requests left over is a refusal, not a rate limit.
    let forbidden = status(403)
        .insert_header("x-ratelimit-remaining", "12")
        .insert_header("x-ratelimit-reset", "5000");
    assert_eq!(
        error_from(forbidden).await,
        GithubError::Api("HTTP 403".into())
    );
    assert_eq!(
        error_from(status(422)).await,
        GithubError::Api("HTTP 422".into())
    );
    assert_eq!(
        error_from(status(502)).await,
        GithubError::Network("HTTP 502".into())
    );
}

#[tokio::test]
async fn retry_after_gives_the_reset_time() {
    for (code, wait) in [(403, 120), (429, 30)] {
        // `retry-after` wins over the reset of a limit that still has room.
        let limited = ResponseTemplate::new(code)
            .insert_header("retry-after", wait.to_string().as_str())
            .insert_header("x-ratelimit-reset", "5000");
        let before = now();
        let error = error_from(limited).await;
        let after = now();
        let GithubError::RateLimited { reset_at } = error else {
            panic!("{error:?}");
        };
        assert!((before + wait..=after + wait).contains(&reset_at));
    }
}

#[tokio::test]
async fn bare_429_waits_a_minute() {
    let before = now();
    let error = error_from(ResponseTemplate::new(429)).await;
    let after = now();
    let GithubError::RateLimited { reset_at } = error else {
        panic!("{error:?}");
    };
    assert!((before + 60..=after + 60).contains(&reset_at));
}

#[tokio::test]
async fn errors_never_quote_the_response_body() {
    for code in [200, 401, 403, 500] {
        let error =
            error_from(ResponseTemplate::new(code).set_body_string("\"leaked body\"")).await;
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains("leaked"), "{shown}");
        assert!(!shown.contains(TOKEN), "{shown}");
    }
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let elsewhere = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&elsewhere)
        .await;
    let redirect = ResponseTemplate::new(302).insert_header("location", elsewhere.uri().as_str());

    assert_eq!(
        error_from(redirect).await,
        GithubError::Api("HTTP 302".into())
    );
}

#[tokio::test]
async fn unreachable_server_is_a_network_error() {
    let gh = Github::new(Endpoints {
        web: "http://127.0.0.1:1".into(),
        api: "http://127.0.0.1:1".into(),
    });

    let error = gh.list_repos(TOKEN).await.unwrap_err();

    assert!(matches!(error, GithubError::Network(_)), "{error:?}");
}
