//! One picture of a repository: its recent branches, open pull requests and
//! activity.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::github::{Conditional, Github, GithubError, query_failed};

/// Branch histories asked for besides the default branch's.
const MAX_BRANCHES: usize = 6;
const ACTIVITY_PAGE: u32 = 100;
// GraphQL page sizes. By GitHub's formula a query with these costs 4 points,
// and 360 polls an hour must stay within 5,000.
const DEFAULT_HISTORY: u32 = 30;
const BRANCH_HISTORY: u32 = 10;
const PULLS: u32 = 20;
const PULL_FILES: u32 = 50;
const PULL_COMMITS: u32 = 10;
const PARENTS: u32 = 2;
const REVIEWS: u32 = 10;
const CHECK_CONTEXTS: u32 = 1;

/// What GitHub shows for an account that no longer exists.
const GHOST: &str = "ghost";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    pub sha: String,
    pub title: String,
    pub body: String,
    /// The GitHub login, or the name in the commit if it matches no account.
    pub author: String,
    pub avatar_url: Option<String>,
    pub at: String,
    pub parents: Vec<String>,
    pub additions: u32,
    pub deletions: u32,
    pub changed_files: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    pub name: String,
    /// Newest first.
    pub commits: Vec<Commit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checks {
    pub passed: u32,
    pub failed: u32,
    /// Also counts the checks still running.
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentBack {
    pub by: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub number: u32,
    pub title: String,
    pub body: String,
    pub author: String,
    pub avatar_url: Option<String>,
    pub head_branch: String,
    pub head_owner: String,
    pub from_fork: bool,
    pub head_sha: String,
    pub created_at: String,
    /// All of them, which can be more than `commits` holds.
    pub commit_count: u32,
    pub checks: Checks,
    pub files: Vec<FileChange>,
    pub sent_back: Option<SentBack>,
    /// Newest first.
    pub commits: Vec<Commit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Push,
    ForcePush,
    BranchCreation,
    BranchDeletion,
    PrMerge,
    MergeQueueMerge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub id: u64,
    pub kind: ActivityKind,
    pub branch: String,
    pub actor: String,
    pub avatar_url: Option<String>,
    pub at: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub owner: String,
    pub name: String,
    pub default_branch: String,
    /// The default branch first; empty for an empty repository.
    pub branches: Vec<Branch>,
    /// The open ones updated last.
    pub pulls: Vec<PullRequest>,
    /// All the open ones, which can be more than `pulls` holds.
    pub pull_count: u32,
    /// Newest first.
    pub activity: Vec<Activity>,
    /// Unix seconds.
    pub fetched_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    pub snapshot: Snapshot,
    /// GraphQL points left until `reset_at`, in Unix seconds.
    pub remaining: u32,
    pub reset_at: u64,
    pub cost: u32,
}

pub struct Fetcher {
    github: Github,
    /// By owner and name.
    cache: HashMap<(String, String), Cached>,
}

#[derive(Default)]
struct Cached {
    default_branch: Option<String>,
    /// The last activity list and its ETag.
    activity: Option<(String, Vec<Activity>)>,
}

impl Fetcher {
    pub fn new(github: Github) -> Self {
        Self {
            github,
            cache: HashMap::new(),
        }
    }

    /// `now` is in Unix seconds.
    pub async fn fetch(
        &mut self,
        token: &str,
        owner: &str,
        name: &str,
        now: u64,
    ) -> Result<Fetched, GithubError> {
        let cached = self
            .cache
            .entry((owner.to_owned(), name.to_owned()))
            .or_default();
        // Needed before the query, to leave it out of the branches asked for.
        let default_branch = match &cached.default_branch {
            Some(branch) => branch.clone(),
            None => {
                let path = format!("/repos/{owner}/{name}");
                let repo: ApiRepository = self.github.get_path(token, &path).await?;
                cached.default_branch = Some(repo.default_branch.clone());
                repo.default_branch
            }
        };
        let activity = activity(&self.github, token, owner, name, cached).await?;
        let candidates = candidates(&activity, &default_branch);
        let data: Data = self
            .github
            .graphql(token, &request(owner, name, &candidates))
            .await?;
        // GitHub says why in `errors` when a repository is gone.
        let repo = data.repository.ok_or_else(query_failed)?;
        let limit = data.rate_limit;
        let reset_at = unix_time(&limit.reset_at)
            .ok_or_else(|| GithubError::Api("unreadable response".into()))?;

        let mut branches = Vec::new();
        let mut default_branch = default_branch;
        if let Some(head) = repo.default_branch_ref {
            default_branch = head.name.clone().unwrap_or(default_branch);
            cached.default_branch = Some(default_branch.clone());
            branches.push(Branch {
                name: default_branch.clone(),
                commits: head.commits(),
            });
            let mut refs = repo.refs;
            for (i, branch) in candidates.into_iter().enumerate() {
                // `None` if the branch has gone since the activity was listed.
                if let Some(Some(found)) = refs.remove(&format!("b{i}"))
                    && found.target.is_some()
                    && branch != default_branch
                {
                    branches.push(Branch {
                        name: branch,
                        commits: found.commits(),
                    });
                }
            }
        }

        Ok(Fetched {
            snapshot: Snapshot {
                owner: owner.to_owned(),
                name: name.to_owned(),
                default_branch,
                branches,
                pull_count: repo.pull_requests.total_count,
                pulls: repo
                    .pull_requests
                    .nodes
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|pull| pull.into_pull(owner))
                    .collect(),
                activity,
                fetched_at: now,
            },
            remaining: limit.remaining,
            reset_at,
            cost: limit.cost,
        })
    }
}

/// Empty if GitHub will not list it; the query that follows still fails if the
/// repository itself cannot be read.
async fn activity(
    github: &Github,
    token: &str,
    owner: &str,
    name: &str,
    cached: &mut Cached,
) -> Result<Vec<Activity>, GithubError> {
    let path = format!("/repos/{owner}/{name}/activity?per_page={ACTIVITY_PAGE}");
    let etag = cached.activity.as_ref().map(|(etag, _)| etag.as_str());
    let answer: Conditional<Vec<ApiActivity>> = github.get_if_changed(token, &path, etag).await?;
    Ok(match answer {
        // Only answered to an ETag, so there is a list.
        Conditional::Unchanged => cached
            .activity
            .as_ref()
            .map(|(_, list)| list.clone())
            .unwrap_or_default(),
        Conditional::Fresh { etag, value } => {
            let list: Vec<_> = value
                .into_iter()
                .filter_map(ApiActivity::into_activity)
                .collect();
            cached.activity = etag.map(|etag| (etag, list.clone()));
            list
        }
        Conditional::Refused => {
            cached.activity = None;
            Vec::new()
        }
    })
}

/// The most recently pushed branches that still exist, the default aside.
/// `activity` is newest first.
fn candidates(activity: &[Activity], default_branch: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    activity
        .iter()
        .filter(|a| seen.insert(a.branch.as_str()))
        .filter(|a| a.kind != ActivityKind::BranchDeletion && a.branch != default_branch)
        .take(MAX_BRANCHES)
        .map(|a| a.branch.clone())
        .collect()
}

const COMMIT_FIELDS: &str = "
fragment commit on Commit {
  oid messageHeadline messageBody committedDate additions deletions changedFilesIfAvailable
  author { name avatarUrl user { login } }
  parents(first: $parents) { nodes { oid } }
}";

/// The GraphQL request body. Branch names go in as variables.
fn request(owner: &str, name: &str, branches: &[String]) -> Value {
    let mut declared = String::new();
    let mut refs = String::new();
    let mut variables = Map::new();
    let sizes = [
        ("defaultHistory", DEFAULT_HISTORY),
        ("pulls", PULLS),
        ("files", PULL_FILES),
        ("pullCommits", PULL_COMMITS),
        ("parents", PARENTS),
        ("reviews", REVIEWS),
        ("contexts", CHECK_CONTEXTS),
    ];
    for (key, size) in sizes {
        declared.push_str(&format!(", ${key}: Int!"));
        variables.insert(key.into(), json!(size));
    }
    // GraphQL rejects a variable that is declared and not used.
    if !branches.is_empty() {
        declared.push_str(", $branchHistory: Int!");
        variables.insert("branchHistory".into(), json!(BRANCH_HISTORY));
    }
    for (i, branch) in branches.iter().enumerate() {
        declared.push_str(&format!(", $b{i}: String!"));
        refs.push_str(&format!(
            "\n    b{i}: ref(qualifiedName: $b{i}) {{ target {{ ... on Commit {{ \
             history(first: $branchHistory) {{ nodes {{ ...commit }} }} }} }} }}"
        ));
        variables.insert(format!("b{i}"), json!(format!("refs/heads/{branch}")));
    }
    variables.insert("owner".into(), json!(owner));
    variables.insert("name".into(), json!(name));
    let query = format!(
        "query($owner: String!, $name: String!{declared}) {{
  rateLimit {{ cost remaining resetAt }}
  repository(owner: $owner, name: $name) {{
    defaultBranchRef {{
      name
      target {{ ... on Commit {{ history(first: $defaultHistory) {{ nodes {{ ...commit }} }} }} }}
    }}
    pullRequests(states: OPEN, first: $pulls, orderBy: {{ field: UPDATED_AT, direction: DESC }}) {{
      totalCount
      nodes {{
        number title body headRefName headRefOid createdAt isCrossRepository
        author {{ login avatarUrl }}
        headRepositoryOwner {{ login }}
        commits(last: $pullCommits) {{ totalCount nodes {{ commit {{ ...commit }} }} }}
        head: commits(last: 1) {{
          nodes {{ commit {{ statusCheckRollup {{ contexts(first: $contexts) {{
            checkRunCount checkRunCountsByState {{ state count }}
            statusContextCount statusContextCountsByState {{ state count }}
          }} }} }} }}
        }}
        files(first: $files) {{ nodes {{ path additions deletions }} }}
        latestOpinionatedReviews(first: $reviews) {{ nodes {{ state submittedAt author {{ login }} }} }}
      }}
    }}{refs}
  }}
}}{COMMIT_FIELDS}"
    );
    json!({ "query": query, "variables": variables })
}

/// Seconds since 1970 for a time as GitHub writes it, `2026-12-28T10:00:00Z`.
fn unix_time(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut date = date.split('-').map(|n| n.parse::<u64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let mut time = time.split(':').map(|n| n.parse::<u64>().ok());
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Count years from March, so that the leap day comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = year * 365 + year / 4 - year / 100 + year / 400 + day_of_year - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

// The shapes GitHub answers in.

#[derive(Deserialize)]
struct ApiRepository {
    default_branch: String,
}

#[derive(Deserialize)]
struct ApiActivity {
    id: u64,
    after: String,
    #[serde(rename = "ref")]
    git_ref: String,
    timestamp: String,
    activity_type: String,
    actor: Option<ApiActor>,
}

#[derive(Deserialize)]
struct ApiActor {
    login: String,
    avatar_url: Option<String>,
}

impl ApiActivity {
    /// `None` for a kind of activity this app does not know.
    fn into_activity(self) -> Option<Activity> {
        let kind = serde_json::from_value(Value::String(self.activity_type)).ok()?;
        let (actor, avatar_url) = match self.actor {
            Some(actor) => (actor.login, actor.avatar_url),
            None => (GHOST.into(), None),
        };
        let branch = self.git_ref.strip_prefix("refs/heads/");
        Some(Activity {
            id: self.id,
            kind,
            branch: branch.unwrap_or(&self.git_ref).to_owned(),
            actor,
            avatar_url,
            at: self.timestamp,
            after: self.after,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    rate_limit: RateLimit,
    repository: Option<Repository>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimit {
    cost: u32,
    remaining: u32,
    reset_at: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    default_branch_ref: Option<Ref>,
    pull_requests: Pulls,
    /// The aliases `b0`, `b1` and so on.
    #[serde(flatten)]
    refs: HashMap<String, Option<Ref>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pulls {
    total_count: u32,
    nodes: Option<Vec<Option<ApiPull>>>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    /// `None`, or `None` entries, where GitHub could not resolve them.
    nodes: Option<Vec<Option<T>>>,
}

impl<T> Nodes<T> {
    fn items(self) -> impl DoubleEndedIterator<Item = T> {
        self.nodes.into_iter().flatten().flatten()
    }
}

#[derive(Deserialize)]
struct Ref {
    /// Asked for on the default branch only.
    name: Option<String>,
    target: Option<Target>,
}

#[derive(Deserialize)]
struct Target {
    history: Nodes<ApiCommit>,
}

impl Ref {
    fn commits(self) -> Vec<Commit> {
        self.target
            .into_iter()
            .flat_map(|target| target.history.items())
            .map(Commit::from)
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiCommit {
    oid: String,
    message_headline: String,
    message_body: String,
    committed_date: String,
    additions: u32,
    deletions: u32,
    changed_files_if_available: Option<u32>,
    author: Option<GitActor>,
    parents: Nodes<Parent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GitActor {
    name: Option<String>,
    avatar_url: Option<String>,
    user: Option<Login>,
}

#[derive(Deserialize)]
struct Login {
    login: String,
}

#[derive(Deserialize)]
struct Parent {
    oid: String,
}

impl From<ApiCommit> for Commit {
    fn from(commit: ApiCommit) -> Self {
        let (author, avatar_url) = match commit.author {
            Some(actor) => (
                actor.user.map(|user| user.login).or(actor.name),
                actor.avatar_url,
            ),
            None => (None, None),
        };
        Self {
            sha: commit.oid,
            title: commit.message_headline,
            body: commit.message_body,
            author: author.unwrap_or_else(|| GHOST.into()),
            avatar_url,
            at: commit.committed_date,
            parents: commit.parents.items().map(|p| p.oid).collect(),
            additions: commit.additions,
            deletions: commit.deletions,
            changed_files: commit.changed_files_if_available.unwrap_or(0),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiPull {
    number: u32,
    title: String,
    body: String,
    head_ref_name: String,
    head_ref_oid: String,
    created_at: String,
    is_cross_repository: bool,
    author: Option<Author>,
    /// `None` once a fork is deleted.
    head_repository_owner: Option<Login>,
    commits: PullCommits,
    head: Nodes<PullCommit<HeadCommit>>,
    files: Option<Nodes<FileChange>>,
    latest_opinionated_reviews: Option<Nodes<Review>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Author {
    login: String,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullCommits {
    total_count: u32,
    nodes: Option<Vec<Option<PullCommit<ApiCommit>>>>,
}

#[derive(Deserialize)]
struct PullCommit<T> {
    commit: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadCommit {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    contexts: Contexts,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contexts {
    check_run_count: u32,
    check_run_counts_by_state: Option<Vec<StateCount>>,
    status_context_count: u32,
    status_context_counts_by_state: Option<Vec<StateCount>>,
}

#[derive(Deserialize)]
struct StateCount {
    state: String,
    count: u32,
}

impl From<Contexts> for Checks {
    fn from(contexts: Contexts) -> Self {
        let mut checks = Self {
            total: contexts.check_run_count + contexts.status_context_count,
            ..Self::default()
        };
        let counts = [
            contexts.check_run_counts_by_state,
            contexts.status_context_counts_by_state,
        ];
        for StateCount { state, count } in counts.into_iter().flatten().flatten() {
            match state.as_str() {
                "SUCCESS" | "NEUTRAL" | "SKIPPED" => checks.passed += count,
                "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED"
                | "STARTUP_FAILURE" => checks.failed += count,
                _ => {}
            }
        }
        checks
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    state: String,
    submitted_at: Option<String>,
    author: Option<Login>,
}

impl ApiPull {
    fn into_pull(self, owner: &str) -> PullRequest {
        let (author, avatar_url) = match self.author {
            Some(author) => (author.login, author.avatar_url),
            None => (GHOST.into(), None),
        };
        let head_owner = match self.head_repository_owner {
            Some(head) => head.login,
            None if self.is_cross_repository => GHOST.into(),
            None => owner.to_owned(),
        };
        let checks = self
            .head
            .items()
            .find_map(|head| head.commit.status_check_rollup)
            .map(|rollup| Checks::from(rollup.contexts))
            .unwrap_or_default();
        let sent_back = self
            .latest_opinionated_reviews
            .into_iter()
            .flat_map(Nodes::items)
            .filter(|review| review.state == "CHANGES_REQUESTED")
            .filter_map(|review| {
                Some(SentBack {
                    by: review.author.map_or_else(|| GHOST.into(), |a| a.login),
                    at: review.submitted_at?,
                })
            })
            // Same-format UTC times sort as text.
            .max_by(|a, b| a.at.cmp(&b.at));
        PullRequest {
            number: self.number,
            title: self.title,
            body: self.body,
            author,
            avatar_url,
            head_branch: self.head_ref_name,
            head_owner,
            from_fork: self.is_cross_repository,
            head_sha: self.head_ref_oid,
            created_at: self.created_at,
            commit_count: self.commits.total_count,
            checks,
            files: self.files.into_iter().flat_map(Nodes::items).collect(),
            sent_back,
            // GitHub lists a pull request's commits oldest first.
            commits: self
                .commits
                .nodes
                .into_iter()
                .flatten()
                .flatten()
                .rev()
                .map(|c| Commit::from(c.commit))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::unix_time;

    #[test]
    fn reads_githubs_times() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_time("2000-02-29T12:30:45Z"), Some(951_827_445));
        assert_eq!(unix_time("2024-03-01T00:00:00Z"), Some(1_709_251_200));
        assert_eq!(unix_time("2026-12-28T10:00:00Z"), Some(1_798_452_000));
        assert_eq!(unix_time("yesterday"), None);
    }
}
