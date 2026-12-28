//! GitHub API queries. Errors carry neither the token nor a response body.

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, HeaderMap, HeaderValue};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::auth::Endpoints;

const TIMEOUT: Duration = Duration::from_secs(30);
const PER_PAGE: usize = 100;
/// GitHub asks for at least this long when a rate limit names no time.
const DEFAULT_WAIT: u64 = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub owner: String,
    pub name: String,
    pub private: bool,
    pub default_branch: String,
    /// ISO 8601 in UTC, as GitHub sends it; `None` if never pushed to.
    pub pushed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GithubError {
    /// The token was rejected.
    Unauthorized,
    NotFound,
    /// Do not ask again before `reset_at`, in Unix seconds.
    RateLimited {
        reset_at: u64,
    },
    /// Worth retrying: the request did not get a proper answer.
    Network(String),
    /// GitHub answered with something unexpected.
    Api(String),
}

impl fmt::Display for GithubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => f.write_str("GitHub rejected the sign-in"),
            Self::NotFound => f.write_str("not found on GitHub"),
            Self::RateLimited { .. } => f.write_str("GitHub's rate limit is used up"),
            Self::Network(why) => write!(f, "could not reach GitHub: {why}"),
            Self::Api(why) => write!(f, "unexpected answer from GitHub: {why}"),
        }
    }
}

impl std::error::Error for GithubError {}

#[derive(Deserialize)]
struct Installations {
    installations: Vec<Installation>,
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
    suspended_at: Option<String>,
}

#[derive(Deserialize)]
struct Repositories {
    repositories: Vec<ApiRepo>,
}

#[derive(Deserialize)]
struct ApiRepo {
    owner: Owner,
    name: String,
    private: bool,
    default_branch: String,
    pushed_at: Option<String>,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

impl From<ApiRepo> for Repo {
    fn from(repo: ApiRepo) -> Self {
        Self {
            owner: repo.owner.login,
            name: repo.name,
            private: repo.private,
            default_branch: repo.default_branch,
            pushed_at: repo.pushed_at,
        }
    }
}

pub struct Github {
    ep: Endpoints,
    /// Kept so that polling reuses connections.
    client: reqwest::Client,
}

impl Github {
    /// Panics if the TLS backend cannot start, like `reqwest::Client::new`.
    pub fn new(ep: Endpoints) -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            // A redirect could take the token somewhere else.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("Git-Graph")
            .default_headers(headers)
            .build()
            .expect("the HTTP client should build");
        Self { ep, client }
    }

    /// Every repository the user can see through the app's installations, most
    /// recently pushed first.
    pub async fn list_repos(&self, token: &str) -> Result<Vec<Repo>, GithubError> {
        let installations = self
            .pages(token, "/user/installations", |page: Installations| {
                page.installations
            })
            .await?;
        let mut repos = Vec::new();
        // A suspended installation answers 403, which would fail the whole list.
        for installation in installations.iter().filter(|i| i.suspended_at.is_none()) {
            let path = format!("/user/installations/{}/repositories", installation.id);
            let found = self
                .pages(token, &path, |page: Repositories| page.repositories)
                .await?;
            repos.extend(found.into_iter().map(Repo::from));
        }
        // Same-format UTC times sort as text, and `None` sorts before them all.
        repos.sort_by(|a, b| b.pushed_at.cmp(&a.pushed_at));
        Ok(repos)
    }

    /// Reads pages until a short one.
    async fn pages<P: DeserializeOwned, T>(
        &self,
        token: &str,
        path: &str,
        items: impl Fn(P) -> Vec<T>,
    ) -> Result<Vec<T>, GithubError> {
        let mut all = Vec::new();
        for page in 1u32.. {
            let url = format!("{}{path}?per_page={PER_PAGE}&page={page}", self.ep.api);
            let batch = items(self.get(token, &url).await?);
            let last = batch.len() < PER_PAGE;
            all.extend(batch);
            if last {
                break;
            }
        }
        Ok(all)
    }

    async fn get<T: DeserializeOwned>(&self, token: &str, url: &str) -> Result<T, GithubError> {
        let response = self
            .client
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(network)?;
        let status = response.status();
        if !status.is_success() {
            return Err(error_for(status, response.headers(), unix_now()));
        }
        let body = response.bytes().await.map_err(network)?;
        // The parser's message can quote values from the body, so drop it.
        serde_json::from_slice(&body).map_err(|_| GithubError::Api("unreadable response".into()))
    }
}

fn network(err: reqwest::Error) -> GithubError {
    GithubError::Network(err.without_url().to_string())
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn error_for(status: StatusCode, headers: &HeaderMap, now: u64) -> GithubError {
    let number = |name: &str| -> Option<u64> { headers.get(name)?.to_str().ok()?.parse().ok() };
    let api = || GithubError::Api(format!("HTTP {}", status.as_u16()));
    match status {
        StatusCode::UNAUTHORIZED => GithubError::Unauthorized,
        StatusCode::NOT_FOUND => GithubError::NotFound,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            let reset_at = if let Some(wait) = number("retry-after") {
                now.saturating_add(wait)
            } else if number("x-ratelimit-remaining") == Some(0) {
                number("x-ratelimit-reset").unwrap_or(now + DEFAULT_WAIT)
            } else if status == StatusCode::TOO_MANY_REQUESTS {
                now + DEFAULT_WAIT
            } else {
                return api();
            };
            GithubError::RateLimited { reset_at }
        }
        s if s.is_server_error() => GithubError::Network(format!("HTTP {}", s.as_u16())),
        _ => api(),
    }
}
