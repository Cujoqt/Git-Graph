# Git-Graph: design and roadmap

Status: screens approved, this document awaiting review.
Screens: [design canvas](https://claude.ai/artifact/NhopRx9Dbi5R24mCvT3Dj5) (private to the owner).

## Intent

A desktop app that shows a GitHub repository's branches, commits and pull
requests moving on one live graph, drawn as a dot matrix. The owner wants to
use it themselves and publish it on GitHub for anyone to use. It follows the
features of the reference video: live graph, pull request list, activity feed,
hover cards, review card, accept, send back, merge animation and empty state.

## Goals

- Sign in with GitHub and pick a repository.
- A graph that updates itself about every 10 seconds.
- Merge a pull request or send it back from the app.
- Ink-on-paper dot-matrix look, with a lot of animation.
- Windows and Mac installers from a public repository, with no server to run.

## Not in the first version

- Dark mode (dropped for now; a black LED board is the preferred direction).
- Instant push updates through a relay server.
- Linux builds, a web version, a phone version.
- Undo after a merge.

## Would count as failure

- The graph shows something that is not true on GitHub.
- A merge happens without a clear confirmation.
- A sign-in token ends up in a log, a file or the repository.

## Approaches considered

| Approach | Trade-off | Result |
|---|---|---|
| Tauri 2: React and TypeScript screens, Rust core | Small installer, low memory; rendering differs a little between Windows and Mac | **Chosen** (owner answered "rust") |
| Electron | Same rendering everywhere; about ten times larger | Not chosen |
| Native Swift and native Windows | Best platform feel; built twice | Not chosen |

For freshness: polling from the app (chosen) needs no server. A webhook relay
is near-instant but must be hosted, paid for and trusted by every user.

## Screens

Sign in, pick a repository, live graph, review card, confirm merge, all caught
up, scrolled-back history, alerts and settings. The canvas is the visual
reference. Its names, people and commits are sample data, coloured initials
stand in for GitHub photos, and its remaining dark-mode code is not used.

## How it works

### Parts

| Part | Does | Depends on |
|---|---|---|
| `auth` (Rust) | Device-code sign-in, token refresh, keychain storage | GitHub OAuth endpoints |
| `github` (Rust) | Queries and actions; the only code that talks to the API | `auth` |
| `sync` (Rust) | Polls, compares with the last snapshot, emits changes | `github` |
| `model` (TypeScript) | Turns snapshots into lanes, rows and events; pure functions | nothing |
| `graph` (React, SVG) | Draws dot lanes and animations from the model | `model` |
| `screens` (React) | The eight screens | `graph`, `sync` events |
| `alerts` (Rust) | System notifications from sync changes | `sync` |

### Sign-in

The app is registered once as a GitHub App with device flow enabled. Only its
public client ID ships in the code; no client secret is needed. The user types
a short code on github.com, then installs the app on the repositories they
choose. Access tokens last 8 hours. The refresh token works once, so the new
pair is saved to the system keychain before the old one is discarded. If
refresh fails, the app returns to the sign-in screen.

Permissions: metadata (read), contents (read and write, needed to merge), pull
requests (read and write), checks and commit statuses (read). Organisation
repositories may need an owner to approve the installation.

### Sync

- The repository on screen is polled every 10 seconds: branches, recent
  commits, open pull requests and check results, in as few GraphQL queries as
  possible. The limit is 5,000 points an hour per user.
- The activity feed uses the repository activity endpoint (pushes, force
  pushes, branches created and deleted, merges). GitHub's Events API is not
  used: it can lag by hours.
- Other watched repositories are polled every 60 seconds, for alerts only.
- When the limit runs low or the network drops, polling slows down and the
  header says how old the picture is.

### What the graph shows

- `main` (the default branch) on the left. A lane per branch with an open pull
  request or a push in the last 7 days, at most six; the rest fold into one
  "more branches" lane.
- Solid dots flow where work happened; dashed lanes are waiting pull requests.
- "Working now" counts people who pushed in the last hour.
- "Pulled" appears only when the default branch is merged into a branch.
  GitHub cannot see someone pulling to their own computer.
- "Sent back" comes from pull request reviews and the app's own comments.

### Review, merge, send back

- Accept asks "Merge into main?" first. There is no Undo.
- The merge names the exact commit the user looked at, so later pushes are not
  merged unseen.
- It uses a merge method the repository allows. Branch protection, conflicts
  and failed checks are shown with GitHub's own reason.
- Send back posts a "request changes" review with the note. GitHub does not
  allow that on your own pull request, so there the note is posted as a comment.

### Motion

Lanes flow, the now marker pulses, new commits drop in with a ripple, review
cards spring open, change bars fill, a merge sends a dot into `main` with a
burst. The system's reduce-motion setting turns it off. Animation pauses when
the window is hidden.

### Testing

`model` and `sync` are tested against recorded GitHub responses. Merge and send
back are tried on a throwaway repository before each release. Both platforms
are checked by eye, since dot rendering can differ.

## Roadmap

| Phase | Delivers | Done when |
|---|---|---|
| 0. Foundation | Tauri project, CI building Windows and Mac, MIT licence, README | Both builds open an empty window |
| 1. Connect | GitHub App, sign-in, keychain, repository picker | Sign in survives a restart and a token refresh; the activity endpoint works with the app's token |
| 2. Live graph | Sync, model, dot lanes, pull request list, activity, hover cards | A push appears within about 10 seconds |
| 3. Review and merge | Review card, confirm, merge, send back, caught-up state | Both actions work on a test repository |
| 4. Motion | The full animation set, reduce-motion support | Smooth on both platforms |
| 5. More | Desktop alerts, scroll-back history, repository switcher, settings | Each matches its screen |
| 6. Release | Installers on GitHub Releases, install instructions | A stranger can install and sign in |
| Later | Dark mode, webhook relay, Linux | |

## What the owner has to do

- Register the GitHub App under their account (instructions in phase 1) and
  provide its client ID.
- Decide about code signing before release. Unsigned builds show warnings on
  Windows and Mac; Apple's developer programme costs about $99 a year.

## Calls made without asking

Change any of these: MIT licence; six-lane cap and 7-day window; "working now"
meaning the last hour; alerts only while the app is running (minimised counts);
comment instead of review on your own pull request; macOS and Windows current
releases only.

## To confirm while building

The activity endpoint's required permission was not stated in the part of the
documentation checked. Phase 1 tests it; if it fails, the feed is built from
the branch snapshots instead.
