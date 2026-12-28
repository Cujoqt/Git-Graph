# Git-Graph: Connect and Live Graph Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Windows and Mac app where you sign in with GitHub, pick a repository and watch its live dot-matrix graph.

**Architecture:** A Rust crate with no Tauri dependency (`core/`) does sign-in, GitHub queries and polling, so it is testable anywhere. A thin Tauri shell (`src-tauri/`) exposes it as commands and events. React screens turn each snapshot into lanes and rows with pure functions, then draw them in SVG.

**Tech Stack:** Tauri 2, Rust (tokio, reqwest 0.13, serde, keyring 3, wiremock), React 19, TypeScript, Vite, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-28-git-graph-app-design.md`. Visual reference: the design canvas linked there.

This plan covers roadmap phases 0 to 2. Phases 3 to 6 get their own plans once this one works.

## Global Constraints

- Windows and macOS only; no server of our own; MIT licence.
- The client ID is public and ships in the app. No client secret anywhere.
- A token never appears in a log, file, error message, repository or the web view. Tokens live in the system keychain only.
- The visible repository is polled every 10 seconds. GitHub's Events API is never used.
- At most six branch lanes (open pull request, or push in the last 7 days); the rest fold into one "more branches" lane.
- "Working now" means distinct people who pushed in the last hour.
- Light theme only: background `#FFFFFF`, ink `#171A21`, muted `#5C6475`; lane colours `#1F57D6`, `#0B7A55`, `#A8267A`, `#5B3FC4`, `#0A7685`, `#A4550A`.
- Lanes are SVG paths, `stroke-width` 6, `stroke-dasharray` "0 7", round caps; waiting pull requests use width 4 and "0 11". `main` is at x=104, lanes at x=134+30·i.
- Fonts Doto (names, times) and Instrument Sans (text) are bundled, never fetched at run time.
- All Rust types that cross to the web view use `#[serde(rename_all = "camelCase")]`.
- Commit messages end with the session's attribution lines.

## Review Focus

1. A pull request from a fork whose branch is called `main` gets its own `owner:main` lane and never merges with our `main` (Tasks 6, 7).
2. An empty repository shows "No commits yet" and keeps polling (Tasks 6, 9).
3. Two callers finding an expired token cause exactly one refresh, because a refresh token works once (Task 3).
4. After sleep or a network drop the last graph stays, the header shows its age, and it recovers without signing in again (Tasks 7, 9).
5. A repository that is deleted, or removed from the installation, while on screen returns you to the picker with a message (Tasks 7, 9).

## File structure

```
core/src/         lib.rs  auth.rs  session.rs  github.rs  snapshot.rs  sync.rs
core/tests/       one file per module above, plus fixtures/
src-tauri/src/    main.rs  commands.rs  keychain.rs
src/              main.tsx  App.tsx  bridge.ts
src/model/        types.ts  lanes.ts  rows.ts   (+ .test.ts)
src/graph/        Graph.tsx  layout.ts
src/screens/      SignIn.tsx  Repos.tsx  Live.tsx  theme.css
.github/workflows/ci.yml
```

---

### Task 1: Foundation

**Files:**
- Create: `package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`, `src/main.tsx`, `src/App.tsx`, `src-tauri/*`, `core/Cargo.toml`, `core/src/lib.rs`, `Cargo.toml` (workspace: `core`, `src-tauri`), `.github/workflows/ci.yml`, `LICENSE`, `.gitignore`
- Modify: `README.md`
- Test: `src/App.test.tsx`

**Interfaces:**
- Produces: `npm test`, `npm run build`, `cargo test -p gitgraph-core`; crate name `gitgraph_core`.

- [ ] **Step 1: Scaffold** with `npm create tauri-app@latest` (React, TypeScript, npm) into a scratch folder, move the files in, and add the `core` workspace member. App name `Git-Graph`, identifier `io.github.cujoqt.gitgraph`, window 1280×820, minimum 960×640.
- [ ] **Step 2: Write the test** `shows the app name`: render `<App />`, assert `screen.getByRole('heading', {name: 'Git-Graph'})`. Run `npm test`; expect FAIL.
- [ ] **Step 3: Render the heading** in `App.tsx`. Run `npm test`; expect PASS.
- [ ] **Step 4: Add CI.** Job `test` (ubuntu): `npm ci`, `npm test`, `npm run build`, `cargo test -p gitgraph-core`. Job `build` (windows-latest, macos-latest): `npm ci`, `npm run tauri build -- --no-bundle`.
- [ ] **Step 5: Commit, push and check** that all three CI jobs pass. The desktop shell cannot be built in the cloud container (no Linux WebKit), so CI is its check.

### Task 2: Device-code sign-in

**Files:**
- Create: `core/src/auth.rs`
- Test: `core/tests/auth.rs`

**Interfaces:**
- Produces:
  - `pub struct Endpoints { pub web: String, pub api: String }` with `Endpoints::github()`
  - `pub struct DeviceCode { pub device_code, user_code, verification_uri: String, pub expires_in, interval: u64 }`
  - `pub struct Tokens { pub access_token, refresh_token: String, pub expires_at: u64 }` (Unix seconds; `Debug` prints `Tokens(..)`)
  - `pub enum AuthError { Expired, Denied, DeviceFlowDisabled, RefreshFailed, Network(String), Bad(String) }`
  - `pub enum Poll { Pending, SlowDown(u64), Done(Tokens) }`
  - `pub async fn start_device(ep: &Endpoints, client_id: &str) -> Result<DeviceCode, AuthError>`
  - `pub async fn poll_device(ep: &Endpoints, client_id: &str, device_code: &str, now: u64) -> Result<Poll, AuthError>`
  - `pub async fn refresh(ep: &Endpoints, client_id: &str, refresh_token: &str, now: u64) -> Result<Tokens, AuthError>`

- [ ] **Step 1: Write failing tests** against a `wiremock` server: `start_returns_the_user_code` (`user_code == "WDJB-MJHT"`); `poll_maps_each_answer` (`authorization_pending`→`Pending`, `slow_down` with interval 10→`SlowDown(10)`, `expired_token`→`Expired`, `access_denied`→`Denied`, `device_flow_disabled`→`DeviceFlowDisabled`); `success_sets_expiry` (`expires_in: 28800`, now 1000 → `expires_at == 29800`); `refresh_sends_no_secret` (body lacks `client_secret`); `debug_hides_tokens` (`format!("{t:?}") == "Tokens(..)"`).
- [ ] **Step 2: Run** `cargo test -p gitgraph-core --test auth`; expect FAIL.
- [ ] **Step 3: Implement.** POST `{web}/login/device/code` with `client_id` and `scope=offline_access`; POST `{web}/login/oauth/access_token` with grant type `urn:ietf:params:oauth:grant-type:device_code` or `refresh_token`; header `Accept: application/json`.
- [ ] **Step 4: Run** the same command; expect PASS.
- [ ] **Step 5: Commit** "Add device-code sign-in".

### Task 3: Session and keychain

**Files:**
- Create: `core/src/session.rs`, `src-tauri/src/keychain.rs`
- Test: `core/tests/session.rs`

**Interfaces:**
- Consumes: `Tokens`, `refresh`, `AuthError` (Task 2).
- Produces:
  - `pub trait TokenStore: Send + Sync { fn load(&self) -> Result<Option<Tokens>, String>; fn save(&self, t: &Tokens) -> Result<(), String>; fn clear(&self) -> Result<(), String>; }`
  - `pub struct Session` with `new(ep, client_id, store: Arc<dyn TokenStore>)`, `async fn token(&self, now: u64) -> Result<Option<String>, AuthError>`, `fn sign_in(&self, t: &Tokens)`, `fn sign_out(&self)`
  - `KeychainStore` implementing `TokenStore` (service `io.github.cujoqt.gitgraph`, one JSON entry)

- [ ] **Step 1: Write failing tests** with an in-memory store: `fresh_token_is_returned_without_a_request`; `refreshes_within_five_minutes_of_expiry`; `concurrent_callers_refresh_once` (`join!` two `token()` calls, mock expects exactly 1 request, both get the new token); `saves_before_returning`; `rejected_refresh_clears_and_fails` (`RefreshFailed`, store empty); `network_error_keeps_tokens` (`Network`, store unchanged).
- [ ] **Step 2: Run** `cargo test -p gitgraph-core --test session`; expect FAIL.
- [ ] **Step 3: Implement.** A `tokio::sync::Mutex` held across load, refresh and save.
- [ ] **Step 4: Run**; expect PASS.
- [ ] **Step 5: Add `KeychainStore`** with `keyring = "3"`, features `apple-native`, `windows-native`. Checked by the CI build and by hand in Task 5.
- [ ] **Step 6: Commit** "Add session refresh and keychain storage".

### Task 4: Repositories

**Files:**
- Create: `core/src/github.rs`
- Test: `core/tests/github.rs`

**Interfaces:**
- Produces:
  - `pub struct Repo { pub owner, name: String, pub private: bool, pub default_branch: String, pub pushed_at: Option<String> }`
  - `pub enum GithubError { Unauthorized, NotFound, RateLimited { reset_at: u64 }, Network(String), Api(String) }`
  - `pub struct Github` with `new(ep: Endpoints)` and `async fn list_repos(&self, token: &str) -> Result<Vec<Repo>, GithubError>`

- [ ] **Step 1: Write failing tests:** `lists_repos_from_every_installation` (two installations, one with 101 repositories over two pages, result sorted by `pushed_at` newest first); `no_installation_is_an_empty_list`; `status_maps_to_errors` (401→`Unauthorized`, 404→`NotFound`, 403 with `x-ratelimit-remaining: 0` and reset 5000→`RateLimited { reset_at: 5000 }`).
- [ ] **Step 2: Run** `cargo test -p gitgraph-core --test github`; expect FAIL.
- [ ] **Step 3: Implement** with `GET /user/installations` and `GET /user/installations/{id}/repositories?per_page=100`.
- [ ] **Step 4: Run**; expect PASS.
- [ ] **Step 5: Commit** "Add repository listing".

### Task 5: Register the app; sign-in and picker screens

**Files:**
- Create: `src-tauri/src/commands.rs`, `src/bridge.ts`, `src/screens/{SignIn,Repos}.tsx`, `src/screens/theme.css`, `docs/register-github-app.md`
- Modify: `src-tauri/src/main.rs`, `src/App.tsx`
- Test: `src/screens/SignIn.test.tsx`, `src/screens/Repos.test.tsx`

**Interfaces:**
- Consumes: Tasks 2 to 4.
- Produces: commands `signed_in() -> bool`, `sign_in_start() -> {userCode, verificationUri}`, `sign_in_wait() -> ()`, `sign_out()`, `list_repos() -> Repo[]`; `bridge.ts` exports one typed function for each. Build variables `GITGRAPH_CLIENT_ID`, `GITGRAPH_APP_SLUG`.

- [ ] **Step 1 (owner): Register the GitHub App** following `docs/register-github-app.md`, which this task writes first: github.com → Settings → Developer settings → New GitHub App; enable device flow; no webhook; permissions Metadata read, Contents read and write, Pull requests read and write, Checks read, Commit statuses read; installable by any account. Send back the client ID and the app's URL name.
- [ ] **Step 2: Write failing tests** with a mocked bridge: `shows the code and opens GitHub` (click "Sign in with GitHub" → text `WDJB-MJHT`, button "Copy code and open GitHub"); `expired code offers a new one`; `lists repositories and filters by search`; `no repositories links to the install page` (`https://github.com/apps/<slug>/installations/new`).
- [ ] **Step 3: Run** `npm test`; expect FAIL.
- [ ] **Step 4: Implement** commands and screens, matching canvas screens 1 and 2 and copying their wording. No command returns a token.
- [ ] **Step 5: Run** `npm test`; expect PASS.
- [ ] **Step 6 (owner): Try a CI build** on a real computer: sign in, restart, still signed in.
- [ ] **Step 7: Check the activity endpoint** with the app's token: `GET /repos/{owner}/{repo}/activity`. Record the result in the spec. If it is refused, stop and revise Task 6 (the fallback is `refs(first: 100)` and building the feed from snapshot differences).
- [ ] **Step 8: Commit** "Add sign-in and repository picker".

### Task 6: Snapshot

**Files:**
- Create: `core/src/snapshot.rs`, `core/tests/fixtures/*.json`, `src/model/types.ts`
- Test: `core/tests/snapshot.rs`

**Interfaces:**
- Consumes: `Github`, `GithubError` (Task 4).
- Produces (mirrored in `types.ts`):
  - `Commit { sha, title, body, author: String, avatar_url: Option<String>, at: String, parents: Vec<String>, additions, deletions, changed_files: u32 }`
  - `Branch { name: String, commits: Vec<Commit> }` (newest first)
  - `FileChange { path: String, additions, deletions: u32 }`; `Checks { passed, failed, total: u32 }`; `SentBack { by, at: String }`
  - `PullRequest { number: u32, title, body, author: String, avatar_url: Option<String>, head_branch: String, head_owner: String, from_fork: bool, head_sha, created_at: String, commit_count: u32, checks: Checks, files: Vec<FileChange>, sent_back: Option<SentBack>, commits: Vec<Commit> }`
  - `ActivityKind` = `push | force_push | branch_creation | branch_deletion | pr_merge | merge_queue_merge` (snake case)
  - `Activity { id: u64, kind: ActivityKind, branch: String, actor: String, avatar_url: Option<String>, at: String, after: String }`
  - `Snapshot { owner, name, default_branch: String, branches: Vec<Branch>, pulls: Vec<PullRequest>, activity: Vec<Activity>, fetched_at: u64 }`
  - `Fetched { snapshot: Snapshot, remaining: u32, reset_at: u64, cost: u32 }`
  - `pub struct Fetcher` with `new(github: Github)` and `async fn fetch(&mut self, token: &str, owner: &str, name: &str, now: u64) -> Result<Fetched, GithubError>`

- [ ] **Step 1: Write failing tests** with recorded-shape fixtures: `parses_branches_pulls_and_activity`; `unchanged_activity_uses_the_etag` (second fetch sends `If-None-Match`, gets 304, keeps the list); `fork_pull_request_is_marked` (`from_fork`, `head_owner`, no local branch added for it); `empty_repository_is_an_empty_snapshot` (null `defaultBranchRef` → empty lists, no error); `queries_only_lane_candidates` (20 recently pushed branches → history requested for at most 6 plus the default).
- [ ] **Step 2: Run** `cargo test -p gitgraph-core --test snapshot`; expect FAIL.
- [ ] **Step 3: Implement.** First REST activity (`per_page=100`, ETag), strip `refs/heads/`. Then one GraphQL query: `rateLimit { cost remaining resetAt }`, default branch `history(first: 30)`, `pullRequests(states: OPEN, first: 20)` with files (50) and commits (10), and one aliased `ref` with `history(first: 10)` for each of the six most recently pushed branches.
- [ ] **Step 4: Run**; expect PASS.
- [ ] **Step 5: Measure** the real query's `cost` against `Cujoqt/Git-Graph`. It must be 10 or less (360 polls an hour within 5,000 points). If higher, lower the page sizes.
- [ ] **Step 6: Commit** "Add repository snapshot".

### Task 7: Sync and lanes

**Files:**
- Create: `core/src/sync.rs`, `src/model/lanes.ts`
- Modify: `src-tauri/src/commands.rs`
- Test: `core/tests/sync.rs`, `src/model/lanes.test.ts`

**Interfaces:**
- Consumes: `Fetcher`, `Fetched` (Task 6), `Session` (Task 3).
- Produces:
  - `pub fn next_delay(remaining: u32, reset_at: u64, failures: u32, now: u64) -> u64` (seconds)
  - `pub enum SyncError { Offline, RateLimited, SignedOut, Gone }`
  - commands `watch(owner, name)`, `unwatch()`; events `snapshot` (payload `Snapshot`, only when content other than `fetched_at` changed) and `sync-status` (`{lastOkAt: number | null, error: "offline" | "rateLimited" | "signedOut" | "gone" | null}`)
  - `buildLanes(s: Snapshot, now: number): { main: Lane; lanes: Lane[]; folded: string[] }` where `Lane = { key: string; label: string; color: string; waiting: boolean; commits: Commit[] }`

- [ ] **Step 1: Write failing Rust tests:** `normal_delay_is_10`; `low_budget_slows_to_60` (remaining 499); `empty_budget_waits_for_reset` (remaining 0, reset 500 s ahead → 500); `failures_back_off` (1→20, 2→40, 10→300); `unchanged_snapshot_is_not_emitted`; `not_found_reports_gone_and_stops`; `network_error_reports_offline_and_keeps_going`.
- [ ] **Step 2: Write failing lane tests:** `six lanes then fold` (8 active branches → 6 lanes, `folded.length === 2`); `push older than 7 days with no pull request is dropped`; `open pull request lanes are waiting`; `fork main does not join our main` (key `someone:main`); `a branch keeps its colour when another appears`.
- [ ] **Step 3: Run** `cargo test -p gitgraph-core --test sync` and `npm test`; expect FAIL.
- [ ] **Step 4: Implement** the loop (one watch at a time; a new `watch` cancels the old) and `buildLanes` (order: pull requests first, then latest push; colour from a hash of the key, stepping past colours already in use).
- [ ] **Step 5: Run** both; expect PASS.
- [ ] **Step 6: Commit** "Add polling and lane model".

### Task 8: Activity rows

**Files:**
- Create: `src/model/rows.ts`
- Test: `src/model/rows.test.ts`

**Interfaces:**
- Consumes: `Snapshot` (Task 6).
- Produces:
  - `Action = 'Pushed' | 'Started' | 'Pulled' | 'Accepted' | 'Sent back' | 'Force pushed' | 'Deleted'`
  - `Row = { id: string; at: number; title: string; who: string; avatarUrl: string | null; branch: string; action: Action; commit: Commit | null }`
  - `buildRows(s: Snapshot): Row[]` (newest first); `workingNow(s: Snapshot, now: number): string[]`

- [ ] **Step 1: Write failing tests:** `push takes the head commit's title`; `new branch reads "New branch: <name>"`; `merging main into a branch is Pulled` (head commit has a parent that is a default-branch commit); `pull request merge is Accepted`; `changes requested adds Sent back`; `working now counts each person once, within 3600 seconds`; `a commit no longer fetched still makes a row` (title "Pushed to <branch>", `commit: null`).
- [ ] **Step 2: Run** `npm test`; expect FAIL.
- [ ] **Step 3: Implement** both functions.
- [ ] **Step 4: Run**; expect PASS.
- [ ] **Step 5: Commit** "Add activity rows".

### Task 9: Live graph screen

**Files:**
- Create: `src/graph/layout.ts`, `src/graph/Graph.tsx`, `src/screens/Live.tsx`
- Modify: `src/App.tsx`, `src/screens/theme.css`
- Test: `src/graph/layout.test.ts`, `src/screens/Live.test.tsx`

**Interfaces:**
- Consumes: `buildLanes`, `buildRows`, `workingNow`, events `snapshot` and `sync-status`, commands `watch`, `unwatch`.
- Produces: `layout(lanes, rows, pulls) -> { paths, nodes, rowTops }`; `<Live repo={Repo} onLeave={(message?: string) => void} />`.

- [ ] **Step 1: Write failing tests:** `layout puts main at 104 and lanes 30 apart from 134`; `lists pull requests with a Review button`; `hover shows message and lines changed`; `no pull requests shows "You are all caught up. New requests will land here."`; `empty repository shows "No commits yet"`; `offline keeps rows and shows "Offline. Last updated 2 minutes ago"`; `gone leaves with "That repository is no longer available."`; `signed out returns to sign-in`.
- [ ] **Step 2: Run** `npm test`; expect FAIL.
- [ ] **Step 3: Implement** to canvas screens 3, 6 and 7: header, dot lanes, avatars from GitHub, pull request list, now line, activity feed, hover card. Scrolling shows older rows already fetched; paging further back is phase 5. "Review" opens the pull request on github.com until phase 3.
- [ ] **Step 4: Run** `npm test` and `npm run build`; expect PASS.
- [ ] **Step 5: Screenshot** the screen with fixture data in the pre-installed Chromium and compare with canvas screen 3.
- [ ] **Step 6 (owner): Acceptance** on a real computer: push a commit; it appears within about 10 seconds.
- [ ] **Step 7: Commit** "Add the live graph screen".

---

### Task 10: Live demo and README

**Files:**
- Create: `src/demo/bridge.ts`, `src/demo/sample.ts`, `.github/workflows/pages.yml`, `scripts/record-demo.mjs`, `docs/media/live-graph.gif`
- Modify: `vite.config.ts`, `package.json`, `README.md`
- Test: `src/demo/bridge.test.ts`

**Interfaces:**
- Consumes: everything `src/bridge.ts` exports, and the screens.
- Produces: `npm run build:demo` → `dist-demo/`, a static site that runs the real screens on sample data. Vite mode `demo` aliases `src/bridge.ts` to `src/demo/bridge.ts`. Base path `/Git-Graph/`.

- [ ] **Step 1: Write failing tests:** `demo bridge exports every name the real bridge exports`; `demo sign-in shows a code and then lists sample repositories`; `demo pushes a new commit every 4 seconds while watched` (fake timers).
- [ ] **Step 2: Run** `npm test`; expect FAIL.
- [ ] **Step 3: Implement.** Sample repository `Git-Graph`, with the branches and commit titles of the design canvas; no network requests; a visible line "Demo with sample data".
- [ ] **Step 4: Run** `npm test` and `npm run build:demo`; expect PASS.
- [ ] **Step 5: Add** `pages.yml`: on push to `main`, build the demo and deploy with `actions/deploy-pages`.
- [ ] **Step 6: Record** the demo's live graph in the pre-installed Chromium into `docs/media/live-graph.gif` (under 5 MB, using `ffmpeg`).
- [ ] **Step 7: Write the README:** what it is, the GIF linking to `https://cujoqt.github.io/Git-Graph/`, a "Try the live demo" link, how to build, what works today and what is coming, licence. State that there are no installers yet.
- [ ] **Step 8: Commit** "Add live demo and README".
