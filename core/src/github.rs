//! GitHub API queries. Errors carry neither the token nor a response body.

use std::fmt;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, ETAG, HeaderMap, HeaderValue, IF_NONE_MATCH};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::auth::Endpoints;
use crate::backend::unix_now;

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

/// What a conditional request came back with.
pub(crate) enum Conditional<T> {
    /// The copy the `etag` belongs to is still current.
    Unchanged,
    Fresh {
        etag: Option<String>,
        value: T,
    },
    /// Not allowed, not there, or nothing to list in an empty repository.
    Refused,
}

#[derive(Deserialize)]
struct GraphQl {
    data: Option<serde_json::Value>,
    #[serde(default)]
    errors: Vec<GraphQlError>,
}

/// The message is left out, so that it cannot end up in a [`GithubError`].
#[derive(Deserialize)]
struct GraphQlError {
    #[serde(rename = "type")]
    kind: Option<String>,
    /// Where in the answer the error happened.
    path: Option<Vec<serde_json::Value>>,
}

impl GraphQlError {
    /// About all the pull requests or the default branch itself. Their absence
    /// would read as there being none. An index in the path means that only one
    /// item in a list is missing.
    fn hides_a_whole_part(&self) -> bool {
        matches!(
            self.path.as_deref(),
            Some([repository, part, rest @ ..])
                if repository == "repository"
                    && (part == "pullRequests" || part == "defaultBranchRef")
                    && !rest.iter().any(serde_json::Value::is_number)
        )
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
        // A suspended installation would only answer 403.
        for installation in installations.iter().filter(|i| i.suspended_at.is_none()) {
            let path = format!("/user/installations/{}/repositories", installation.id);
            match self
                .pages(token, &path, |page: Repositories| page.repositories)
                .await
            {
                Ok(found) => repos.extend(found.into_iter().map(Repo::from)),
                // Suspended or removed since it was listed, or closed to this
                // user, say by an organisation's rules. The others still count.
                Err(GithubError::NotFound) => {}
                Err(GithubError::Api(why)) if why == "HTTP 403" => {}
                Err(error) => return Err(error),
            }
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

    /// `path` starts with `/`.
    pub(crate) async fn get_path<T: DeserializeOwned>(
        &self,
        token: &str,
        path: &str,
    ) -> Result<T, GithubError> {
        self.get(token, &format!("{}{path}", self.ep.api)).await
    }

    pub(crate) async fn get_if_changed<T: DeserializeOwned>(
        &self,
        token: &str,
        path: &str,
        etag: Option<&str>,
    ) -> Result<Conditional<T>, GithubError> {
        let url = format!("{}{path}", self.ep.api);
        let mut request = self.client.get(url).bearer_auth(token);
        if let Some(etag) = etag {
            request = request.header(IF_NONE_MATCH, etag);
        }
        let response = request.send().await.map_err(network)?;
        let status = response.status();
        if status == StatusCode::NOT_MODIFIED && etag.is_some() {
            return Ok(Conditional::Unchanged);
        }
        if !status.is_success() {
            return match error_for(status, response.headers(), unix_now()) {
                error @ GithubError::RateLimited { .. } => Err(error),
                _ if matches!(status.as_u16(), 403 | 404 | 409) => Ok(Conditional::Refused),
                error => Err(error),
            };
        }
        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let value = read(response).await?;
        Ok(Conditional::Fresh { etag, value })
    }

    /// The `data` of a GraphQL query about one `repository`. Errors about
    /// single items in it are ignored: those are `null` in `data`.
    pub(crate) async fn graphql<T: DeserializeOwned>(
        &self,
        token: &str,
        body: &serde_json::Value,
    ) -> Result<T, GithubError> {
        let response = self
            .client
            .post(format!("{}/graphql", self.ep.api))
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .map_err(network)?;
        let status = response.status();
        if !status.is_success() {
            return Err(error_for(status, response.headers(), unix_now()));
        }
        let headers = response.headers().clone();
        let answer: GraphQl = read(response).await?;
        if !answer.errors.is_empty() {
            let repository = answer.data.as_ref().and_then(|d| d.get("repository"));
            let usable = repository.is_some_and(|r| !r.is_null());
            if let Some(error) = graphql_error(&answer.errors, usable, &headers, unix_now()) {
                return Err(error);
            }
        }
        answer
            .data
            .and_then(|data| serde_json::from_value(data).ok())
            .ok_or_else(unreadable)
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
        read(response).await
    }
}

async fn read<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, GithubError> {
    let body = response.bytes().await.map_err(network)?;
    // The parser's message can quote values from the body, so drop it.
    serde_json::from_slice(&body).map_err(|_| unreadable())
}

fn unreadable() -> GithubError {
    GithubError::Api("unreadable response".into())
}

/// Why an answer with `errors` cannot be used, or `None` if it can. `usable`
/// says whether it holds the repository.
fn graphql_error(
    errors: &[GraphQlError],
    usable: bool,
    headers: &HeaderMap,
    now: u64,
) -> Option<GithubError> {
    let is = |e: &GraphQlError, kind: &str| e.kind.as_deref() == Some(kind);
    let wait = number(headers, "retry-after");
    let limited = wait.is_some()
        || number(headers, "x-ratelimit-remaining") == Some(0)
        || errors
            .iter()
            .any(|e| is(e, "RATE_LIMITED") || is(e, "RATE_LIMIT"));
    if limited {
        let reset_at = match wait {
            Some(wait) => now.saturating_add(wait),
            None => number(headers, "x-ratelimit-reset").unwrap_or(now + DEFAULT_WAIT),
        };
        return Some(GithubError::RateLimited { reset_at });
    }
    if usable && !errors.iter().any(GraphQlError::hides_a_whole_part) {
        return None;
    }
    let gone = errors.iter().any(|e| {
        is(e, "NOT_FOUND") && matches!(e.path.as_deref(), Some([field]) if field == "repository")
    });
    Some(if gone {
        GithubError::NotFound
    } else {
        query_failed()
    })
}

pub(crate) fn query_failed() -> GithubError {
    GithubError::Api("GraphQL query failed".into())
}

fn number(headers: &HeaderMap, name: &str) -> Option<u64> {
    headers.get(name)?.to_str().ok()?.parse().ok()
}

fn network(err: reqwest::Error) -> GithubError {
    GithubError::Network(err.without_url().to_string())
}

fn error_for(status: StatusCode, headers: &HeaderMap, now: u64) -> GithubError {
    let api = || GithubError::Api(format!("HTTP {}", status.as_u16()));
    match status {
        StatusCode::UNAUTHORIZED => GithubError::Unauthorized,
        StatusCode::NOT_FOUND => GithubError::NotFound,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            let reset_at = if let Some(wait) = number(headers, "retry-after") {
                now.saturating_add(wait)
            } else if number(headers, "x-ratelimit-remaining") == Some(0) {
                number(headers, "x-ratelimit-reset").unwrap_or(now + DEFAULT_WAIT)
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
