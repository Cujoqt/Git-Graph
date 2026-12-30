// An invented repository for the demo: the branches and commit titles of the
// design, with made-up people.
import type { Repo } from "../bridge";
import type { Activity, ActivityKind, Commit, PullRequest, Snapshot } from "../model/types";

const OWNER = "sample-team";
const MINUTE = 60;
const HOUR = 60 * MINUTE;

/** `now` here and below is in Unix seconds. */
const iso = (at: number) => new Date(at * 1000).toISOString();

export function repos(now: number): Repo[] {
  const repo = (name: string, isPrivate: boolean, ago: number): Repo => ({
    owner: OWNER,
    name,
    private: isPrivate,
    defaultBranch: "main",
    pushedAt: iso(now - ago),
  });
  return [
    repo("Git-Graph", false, 3 * MINUTE),
    repo("dot-lab", false, HOUR),
    repo("marketing-site", false, 26 * HOUR),
    repo("design-notes", true, 6 * 24 * HOUR),
  ];
}

/** Numbers commits and activity, so that no two are alike. */
let made = 0;

function commit(
  title: string,
  body: string,
  author: string,
  at: number,
  [changedFiles, additions, deletions]: number[],
  parents: string[] = [],
): Commit {
  const sha = (++made).toString(16).padStart(40, "0");
  return {
    sha,
    title,
    body,
    author,
    avatarUrl: null,
    at: iso(at),
    parents,
    additions,
    deletions,
    changedFiles,
  };
}

function activity(
  kind: ActivityKind,
  branch: string,
  actor: string,
  at: number,
  after = "",
): Activity {
  return { id: ++made, kind, branch, actor, avatarUrl: null, at: iso(at), after };
}

export function sample(owner: string, name: string, now: number): Snapshot {
  const main: Commit[] = [];
  const feed: Activity[] = [];
  const branches = new Map<string, Commit[]>();

  // Oldest first. Each call puts a commit on a branch and says who pushed it.
  const push = (
    branch: string,
    ago: number,
    who: string,
    title: string,
    body: string,
    size: number[],
    kind: ActivityKind = "push",
    parents: string[] = [],
  ) => {
    const list = branch === "main" ? main : (branches.get(branch) ?? []);
    if (branch !== "main") branches.set(branch, list);
    const next = commit(title, body, who, now - ago, size, parents);
    list.unshift(next);
    feed.unshift(activity(kind, branch, who, now - ago, next.sha));
  };

  push("main", 30 * HOUR, "Noah", "Speed up the first load", "Draws the graph before avatars.", [5, 77, 52], "pr_merge");
  push("main", 28 * HOUR, "Noah", "Release version 2.3", "Version bump and release notes.", [2, 31, 4], "pr_merge");
  push("main", 26 * HOUR, "Maya", "Fix the crash on empty repos", "Handles repositories with no commits.", [1, 8, 3]);
  push("feat/dot-lanes", 95 * MINUTE, "Tomas", "Draw the dotted branch lanes", "Every branch gets its own colour and lane.", [2, 154, 42]);
  push("feat/github-sign-in", 55 * MINUTE, "Maya", "Sign in with GitHub", "Connect your account with a short code.", [3, 176, 14]);
  push("feat/repo-switcher", 50 * MINUTE, "Jonas", "Add the repository menu", "First version of the switcher.", [4, 210, 2]);
  push("feat/repo-switcher", 41 * MINUTE, "Jonas", "Merged main into feat/repo-switcher", "Brings the branch up to date with main.", [6, 90, 31], "push", [branches.get("feat/repo-switcher")![0].sha, main[0].sha]);
  feed.unshift(activity("branch_creation", "feat/desktop-alerts", "Ines", now - 37 * MINUTE));
  push("feat/led-dark-mode", 24 * MINUTE, "Leo", "Add glow to the lane dots", "Soft glow on every lit dot.", [1, 118, 0]);
  push("feat/desktop-alerts", 14 * MINUTE, "Ines", "Alert when checks fail", "Shows a system notification with the failing check.", [1, 22, 9]);
  push("feat/repo-switcher", 9 * MINUTE, "Jonas", "Remember the last repository", "Opens the repository you watched last.", [3, 61, 12]);
  push("feat/desktop-alerts", 3 * MINUTE, "Ines", "Retry when GitHub is busy", "Tries three times before showing an error.", [2, 48, 4]);

  const pull = (
    number: number,
    branch: string,
    title: string,
    body: string,
    ago: number,
    passed: number,
  ): PullRequest => {
    const commits = branches.get(branch)!;
    return {
      number,
      title,
      body,
      author: commits[0].author,
      avatarUrl: null,
      headBranch: branch,
      headOwner: owner,
      fromFork: false,
      headSha: commits[0].sha,
      createdAt: iso(now - ago),
      commitCount: commits.length,
      checks: { passed, failed: 0, total: 3 },
      files: [],
      sentBack: null,
      commits,
    };
  };

  return {
    owner,
    name,
    defaultBranch: "main",
    branches: [
      { name: "main", commits: main },
      ...[...branches].map(([branch, commits]) => ({ name: branch, commits })),
    ],
    pulls: [
      pull(12, "feat/led-dark-mode", "LED dark mode", "A true black board with glowing dots for the whole app.", 20 * MINUTE, 2),
      pull(11, "feat/github-sign-in", "Sign in with GitHub", "Connect your account with a short code and choose which repositories the app can see.", 50 * MINUTE, 3),
      pull(10, "feat/dot-lanes", "Draw the dotted branch lanes", "Every branch gets its own colour and lane, drawn as a stream of dots.", 90 * MINUTE, 3),
    ],
    pullCount: 3,
    activity: feed,
    fetchedAt: now,
  };
}

const NEXT = [
  ["feat/desktop-alerts", "Ines", "Animate the merge into main"],
  ["feat/repo-switcher", "Jonas", "Smooth the lane curves"],
  ["feat/led-dark-mode", "Leo", "Light up new commits"],
  ["feat/github-sign-in", "Maya", "Keep the sign-in in the keychain"],
];

/** Enough to fill a tall window, so that a demo left open does not grow. */
const KEPT = 30;

/** `snapshot` after the push numbered `turn`, counting from 0. */
export function pushed(snapshot: Snapshot, turn: number, now: number): Snapshot {
  const [branch, who, title] = NEXT[turn % NEXT.length];
  const old = snapshot.branches.find((b) => b.name === branch)!.commits;
  const next = commit(title, `${title}.`, who, now, [1, 24, 3], [old[0].sha]);
  const commits = [next, ...old].slice(0, KEPT);
  return {
    ...snapshot,
    branches: snapshot.branches.map((b) => (b.name === branch ? { name: branch, commits } : b)),
    pulls: snapshot.pulls.map((p) =>
      p.headBranch === branch
        ? { ...p, headSha: next.sha, commitCount: p.commitCount + 1, commits }
        : p,
    ),
    activity: [activity("push", branch, who, now, next.sha), ...snapshot.activity].slice(0, KEPT),
    fetchedAt: now,
  };
}
