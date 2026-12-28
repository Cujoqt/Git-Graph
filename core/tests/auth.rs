use gitgraph_core::auth::*;
use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const DEVICE: &str = "/login/device/code";
const TOKEN: &str = "/login/oauth/access_token";

fn endpoints(server: &MockServer) -> Endpoints {
    Endpoints {
        web: server.uri(),
        api: server.uri(),
    }
}

async fn server_with(route: &str, status: u16, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(route))
        .and(header("accept", "application/json"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn token_body() -> Value {
    json!({
        "access_token": "ghu_secret_access",
        "refresh_token": "ghr_secret_refresh",
        "expires_in": 28800,
        "token_type": "bearer"
    })
}

async fn poll(status: u16, body: Value) -> Result<Poll, AuthError> {
    let server = server_with(TOKEN, status, body).await;
    poll_device(&endpoints(&server), "cid", "dev123", 1000).await
}

#[test]
fn github_endpoints() {
    let ep = Endpoints::github();
    assert_eq!(ep.web, "https://github.com");
    assert_eq!(ep.api, "https://api.github.com");
}

#[tokio::test]
async fn start_returns_the_user_code() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(DEVICE))
        .and(header("accept", "application/json"))
        .and(body_string_contains("client_id=cid"))
        .and(body_string_contains("scope=offline_access"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "dev123",
            "user_code": "WDJB-MJHT",
            "verification_uri": "https://github.com/login/device",
            "expires_in": 900,
            "interval": 5
        })))
        .expect(1)
        .mount(&server)
        .await;

    let code = start_device(&endpoints(&server), "cid").await.unwrap();

    assert_eq!(code.user_code, "WDJB-MJHT");
    assert_eq!(code.device_code, "dev123");
    assert_eq!(code.verification_uri, "https://github.com/login/device");
    assert_eq!((code.expires_in, code.interval), (900, 5));
    assert!(!format!("{code:?}").contains("dev123"));
}

#[tokio::test]
async fn start_reports_device_flow_disabled() {
    for status in [200, 400] {
        let server = server_with(DEVICE, status, json!({"error": "device_flow_disabled"})).await;
        let err = start_device(&endpoints(&server), "cid").await.unwrap_err();
        assert_eq!(err, AuthError::DeviceFlowDisabled);
    }
}

#[tokio::test]
async fn poll_sends_the_device_grant() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN))
        .and(body_string_contains("client_id=cid"))
        .and(body_string_contains("device_code=dev123"))
        .and(body_string_contains(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body()))
        .expect(1)
        .mount(&server)
        .await;

    let poll = poll_device(&endpoints(&server), "cid", "dev123", 1000).await;
    assert!(matches!(poll, Ok(Poll::Done(_))));
}

#[tokio::test]
async fn poll_maps_each_answer() {
    for status in [200, 400] {
        let answer = |e: &str| json!({"error": e, "interval": 10});
        assert!(matches!(
            poll(status, answer("authorization_pending")).await,
            Ok(Poll::Pending)
        ));
        assert!(matches!(
            poll(status, answer("slow_down")).await,
            Ok(Poll::SlowDown(10))
        ));
        for (code, expected) in [
            ("expired_token", AuthError::Expired),
            ("access_denied", AuthError::Denied),
            ("device_flow_disabled", AuthError::DeviceFlowDisabled),
        ] {
            assert_eq!(poll(status, answer(code)).await.unwrap_err(), expected);
        }
    }
}

#[tokio::test]
async fn success_sets_expiry() {
    let Ok(Poll::Done(t)) = poll(200, token_body()).await else {
        panic!("expected tokens");
    };
    assert_eq!(t.access_token, "ghu_secret_access");
    assert_eq!(t.refresh_token, "ghr_secret_refresh");
    assert_eq!(t.expires_at, 29800);
}

#[tokio::test]
async fn debug_hides_tokens() {
    let Ok(done) = poll(200, token_body()).await else {
        panic!("expected tokens");
    };
    assert_eq!(format!("{done:?}"), "Done(Tokens(..))");
    let Poll::Done(t) = done else {
        panic!("expected tokens");
    };
    assert_eq!(format!("{t:?}"), "Tokens(..)");
}

#[tokio::test]
async fn errors_never_echo_the_response() {
    let bodies = [
        // Wrong type for a field, so the parser sees the token.
        (
            200,
            json!({"access_token": "a", "refresh_token": "b", "expires_in": "ghu_secret"}),
        ),
        // No expiry or refresh token.
        (200, json!({"access_token": "ghu_secret"})),
        (200, json!({"error": "ghu_secret value"})),
        (400, json!({"message": "ghu_secret"})),
        (502, json!({"message": "ghu_secret"})),
    ];
    for (status, body) in bodies {
        let err = poll(status, body).await.unwrap_err();
        assert!(!format!("{err:?} {err}").contains("ghu_secret"), "{err:?}");
    }
}

#[tokio::test]
async fn server_errors_are_network_errors() {
    assert!(matches!(
        poll(502, json!({})).await,
        Err(AuthError::Network(_))
    ));
    let server = server_with(TOKEN, 503, json!({})).await;
    let result = refresh(&endpoints(&server), "cid", "ghr_old", 0).await;
    assert!(matches!(result, Err(AuthError::Network(_))));
}

#[tokio::test]
async fn unreachable_server_is_a_network_error() {
    let ep = Endpoints {
        web: "http://127.0.0.1:1".into(),
        api: "http://127.0.0.1:1".into(),
    };
    let result = refresh(&ep, "cid", "ghr_old", 0).await;
    assert!(matches!(result, Err(AuthError::Network(_))));
}

#[tokio::test]
async fn refresh_sends_no_secret() {
    let server = server_with(TOKEN, 200, token_body()).await;

    let t = refresh(&endpoints(&server), "cid", "ghr_old", 1000)
        .await
        .unwrap();
    assert_eq!(t.expires_at, 29800);

    let requests = server.received_requests().await.unwrap();
    let body = String::from_utf8(requests[0].body.clone()).unwrap();
    assert!(body.contains("client_id=cid"));
    assert!(body.contains("grant_type=refresh_token"));
    assert!(body.contains("refresh_token=ghr_old"));
    assert!(!body.contains("client_secret"));
}

#[tokio::test]
async fn rejected_refresh_fails() {
    for status in [200, 400, 401] {
        for code in ["bad_refresh_token", "invalid_grant"] {
            let err = refresh_error(status, json!({"error": code})).await;
            assert_eq!(err, AuthError::RefreshFailed, "{status} {code}");
        }
    }
}

async fn refresh_error(status: u16, body: Value) -> AuthError {
    let server = server_with(TOKEN, status, body).await;
    refresh(&endpoints(&server), "cid", "ghr_old", 0)
        .await
        .unwrap_err()
}

#[tokio::test]
async fn other_refresh_answers_keep_the_grant() {
    let bad = [
        (200, json!({"error": "incorrect_client_credentials"})),
        (404, json!({"error": "Not Found"})),
        (403, json!({"error": "blocked"})),
        (400, json!({"message": "Bad Request"})),
        (401, json!({"message": "Bad credentials"})),
        (401, json!({})),
    ];
    for (status, body) in bad {
        let err = refresh_error(status, body.clone()).await;
        assert!(matches!(err, AuthError::Bad(_)), "{status} {body}: {err:?}");
    }
    let err = refresh_error(200, json!({"error": "temporarily_unavailable"})).await;
    assert!(matches!(err, AuthError::Network(_)), "{err:?}");
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let server = MockServer::start().await;
    Mock::given(path(TOKEN))
        .respond_with(ResponseTemplate::new(307).insert_header("location", "/elsewhere"))
        .mount(&server)
        .await;
    Mock::given(path("/elsewhere"))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body()))
        .expect(0)
        .mount(&server)
        .await;

    let result = refresh(&endpoints(&server), "cid", "ghr_old", 0).await;
    assert!(matches!(result, Err(AuthError::Bad(_))));
}

#[test]
fn secret_json_round_trips() {
    let t = Tokens {
        access_token: "ghu_a".into(),
        refresh_token: "ghr_b".into(),
        expires_at: 7,
    };
    let back = Tokens::from_secret_json(&t.to_secret_json()).unwrap();
    assert_eq!(back.access_token, "ghu_a");
    assert_eq!(back.refresh_token, "ghr_b");
    assert_eq!(back.expires_at, 7);
    for junk in ["", "{}", r#"{"access_token":"ghu_a"}"#] {
        assert!(Tokens::from_secret_json(junk).is_none(), "{junk}");
    }
}
