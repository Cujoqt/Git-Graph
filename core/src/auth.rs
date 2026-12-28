//! GitHub device-code sign-in and token refresh. The client ID is public and no
//! client secret is ever sent. Neither errors nor `Debug` output carry a token
//! or a response body.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

const TIMEOUT: Duration = Duration::from_secs(30);
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// Where GitHub lives; tests point both at a local server.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub web: String,
    pub api: String,
}

impl Endpoints {
    pub fn github() -> Self {
        Self {
            web: "https://github.com".into(),
            api: "https://api.github.com".into(),
        }
    }
}

#[derive(Clone, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

impl fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `device_code` can be exchanged for tokens, so it stays out.
        f.debug_struct("DeviceCode")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// Not `Serialize`, so it cannot be returned to the web view by accident.
#[derive(Clone)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds.
    pub expires_at: u64,
}

/// The keychain's form of [`Tokens`].
#[derive(Serialize, Deserialize)]
struct SecretTokens {
    access_token: String,
    refresh_token: String,
    expires_at: u64,
}

impl Tokens {
    /// Holds both tokens in the clear: for the system keychain only.
    pub fn to_secret_json(&self) -> String {
        let secret = SecretTokens {
            access_token: self.access_token.clone(),
            refresh_token: self.refresh_token.clone(),
            expires_at: self.expires_at,
        };
        serde_json::to_string(&secret).expect("strings and a number always serialise")
    }

    /// `None` if `json` is not what [`Self::to_secret_json`] writes. The parser's
    /// message is dropped because it can quote a token.
    pub fn from_secret_json(json: &str) -> Option<Self> {
        let secret: SecretTokens = serde_json::from_str(json).ok()?;
        Some(Self {
            access_token: secret.access_token,
            refresh_token: secret.refresh_token,
            expires_at: secret.expires_at,
        })
    }
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tokens(..)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    /// The device code ran out before the user entered it.
    Expired,
    Denied,
    DeviceFlowDisabled,
    /// GitHub rejected the refresh token; the user has to sign in again.
    RefreshFailed,
    /// Worth retrying: the request did not get a proper answer.
    Network(String),
    /// GitHub answered with something unexpected.
    Bad(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expired => f.write_str("the sign-in code expired"),
            Self::Denied => f.write_str("sign-in was cancelled"),
            Self::DeviceFlowDisabled => f.write_str("device flow is disabled for this app"),
            Self::RefreshFailed => f.write_str("the sign-in can no longer be refreshed"),
            Self::Network(why) => write!(f, "could not reach GitHub: {why}"),
            Self::Bad(why) => write!(f, "unexpected answer from GitHub: {why}"),
        }
    }
}

impl std::error::Error for AuthError {}

#[derive(Debug)]
pub enum Poll {
    Pending,
    /// Wait this many seconds between polls from now on.
    SlowDown(u64),
    Done(Tokens),
}

/// An HTTP answer below 500. No `Debug`: the body may hold tokens.
struct Answer {
    status: u16,
    body: Vec<u8>,
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
}

impl Answer {
    /// GitHub reports OAuth errors in an `error` field, usually with status 200.
    fn oauth_error(&self) -> Option<OAuthError> {
        serde_json::from_slice(&self.body).ok()
    }

    fn parse<T: for<'de> Deserialize<'de>>(&self) -> Result<T, AuthError> {
        if !(200..300).contains(&self.status) {
            return Err(AuthError::Bad(format!("HTTP {}", self.status)));
        }
        // The parser's message can quote values from the body, so drop it.
        serde_json::from_slice(&self.body).map_err(|_| AuthError::Bad("unreadable response".into()))
    }

    fn tokens(&self, now: u64) -> Result<Tokens, AuthError> {
        let reply: TokenReply = self.parse()?;
        Ok(Tokens {
            access_token: reply.access_token,
            refresh_token: reply.refresh_token,
            expires_at: now.saturating_add(reply.expires_in),
        })
    }
}

fn network(err: reqwest::Error) -> AuthError {
    AuthError::Network(err.without_url().to_string())
}

/// Only known codes are repeated back; anything else could be arbitrary text.
fn error_for(code: &str) -> AuthError {
    match code {
        "expired_token" => AuthError::Expired,
        "access_denied" => AuthError::Denied,
        "device_flow_disabled" => AuthError::DeviceFlowDisabled,
        "incorrect_client_credentials" | "incorrect_device_code" | "unsupported_grant_type" => {
            AuthError::Bad(code.into())
        }
        _ => AuthError::Bad("unknown OAuth error".into()),
    }
}

async fn post(ep: &Endpoints, path: &str, form: &[(&str, &str)]) -> Result<Answer, AuthError> {
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        // A redirect would resend the form, refresh token included.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(network)?;
    let response = client
        .post(format!("{}{path}", ep.web))
        .header(reqwest::header::ACCEPT, "application/json")
        .form(form)
        .send()
        .await
        .map_err(network)?;
    let status = response.status();
    if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(AuthError::Network(format!("HTTP {}", status.as_u16())));
    }
    let body = response.bytes().await.map_err(network)?.to_vec();
    Ok(Answer {
        status: status.as_u16(),
        body,
    })
}

pub async fn start_device(ep: &Endpoints, client_id: &str) -> Result<DeviceCode, AuthError> {
    let form = [("client_id", client_id), ("scope", "offline_access")];
    let answer = post(ep, "/login/device/code", &form).await?;
    match answer.oauth_error() {
        Some(e) => Err(error_for(&e.error)),
        None => answer.parse(),
    }
}

/// Asks once whether the user has entered the code. `now` is in Unix seconds.
pub async fn poll_device(
    ep: &Endpoints,
    client_id: &str,
    device_code: &str,
    now: u64,
) -> Result<Poll, AuthError> {
    let form = [
        ("client_id", client_id),
        ("device_code", device_code),
        ("grant_type", DEVICE_GRANT),
    ];
    let answer = post(ep, "/login/oauth/access_token", &form).await?;
    match answer.oauth_error() {
        Some(e) => match e.error.as_str() {
            "authorization_pending" => Ok(Poll::Pending),
            // GitHub sends the new interval; 10 is its default of 5 plus 5.
            "slow_down" => Ok(Poll::SlowDown(e.interval.unwrap_or(10))),
            code => Err(error_for(code)),
        },
        None => answer.tokens(now).map(Poll::Done),
    }
}

/// Polls until the user has entered `code`, keeping GitHub's interval and
/// stopping once the code has run out. `now` gives Unix seconds and `sleep`
/// does the pausing. A request that gets no proper answer is tried again.
/// Drop the future to give up.
pub async fn wait_for_device<F: Future<Output = ()>>(
    ep: &Endpoints,
    client_id: &str,
    code: &DeviceCode,
    now: impl Fn() -> u64,
    mut sleep: impl FnMut(Duration) -> F,
) -> Result<Tokens, AuthError> {
    let deadline = now().saturating_add(code.expires_in);
    let mut interval = code.interval.max(1);
    loop {
        sleep(Duration::from_secs(interval)).await;
        if now() >= deadline {
            return Err(AuthError::Expired);
        }
        match poll_device(ep, client_id, &code.device_code, now()).await {
            Ok(Poll::Done(tokens)) => return Ok(tokens),
            Ok(Poll::Pending) | Err(AuthError::Network(_)) => {}
            Ok(Poll::SlowDown(asked)) => {
                interval = if asked > interval {
                    asked
                } else {
                    interval.saturating_add(5)
                };
            }
            Err(other) => return Err(other),
        }
    }
}

/// Swaps a refresh token for a new pair. A refresh token works only once.
pub async fn refresh(
    ep: &Endpoints,
    client_id: &str,
    refresh_token: &str,
    now: u64,
) -> Result<Tokens, AuthError> {
    let form = [
        ("client_id", client_id),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
    ];
    let answer = post(ep, "/login/oauth/access_token", &form).await?;
    let Some(e) = answer.oauth_error() else {
        return answer.tokens(now);
    };
    // `RefreshFailed` makes the caller discard the tokens, so only a code that
    // says the grant is dead may produce it.
    Err(match e.error.as_str() {
        "bad_refresh_token" | "invalid_grant" => AuthError::RefreshFailed,
        "temporarily_unavailable" => AuthError::Network("temporarily unavailable".into()),
        code @ ("incorrect_client_credentials" | "unsupported_grant_type") => {
            AuthError::Bad(code.into())
        }
        _ => AuthError::Bad("unknown OAuth error".into()),
    })
}
