// What the activity feed says happened.
import type { Activity, Commit, PullRequest, Snapshot } from "./types";

export type Action =
  | "Pushed"
  | "Started"
  | "Pulled"
  | "Accepted"
  | "Sent back"
  | "Force pushed"
  | "Deleted";

export type Row = {
  id: string;
  /** Unix seconds. */
  at: number;
  title: string;
  who: string;
  avatarUrl: string | null;
  /** The key of the branch's lane. */
  branch: string;
  action: Action;
  commit: Commit | null;
};

const WORKING_SECS = 60 * 60;

const seconds = (at: string) => Date.parse(at) / 1000;

const laneKey = (pull: PullRequest) =>
  pull.fromFork ? `${pull.headOwner}:${pull.headBranch}` : pull.headBranch;

/**
 * Newest first. GitHub may refuse the activity list, and then there is a row
 * for each commit instead.
 */
export function buildRows(s: Snapshot): Row[] {
  const main = s.branches.find((b) => b.name === s.defaultBranch);
  const onMain = new Set(main?.commits.map((c) => c.sha));
  // Whether this is the default branch being merged into another one.
  const pulled = (branch: string, commit: Commit | null) =>
    branch !== s.defaultBranch && !!commit?.parents.slice(1).some((sha) => onMain.has(sha));

  const rows =
    s.activity.length > 0 ? activityRows(s, pulled) : commitRows(s, pulled);

  for (const pull of s.pulls) {
    if (!pull.sentBack) continue;
    rows.push({
      id: `sent-back-${pull.number}`,
      at: seconds(pull.sentBack.at),
      title: pull.title,
      who: pull.sentBack.by,
      avatarUrl: null,
      branch: laneKey(pull),
      action: "Sent back",
      // The head may have moved since the review.
      commit: null,
    });
  }
  return rows.sort((a, b) => b.at - a.at);
}

type Pulled = (branch: string, commit: Commit | null) => boolean;

function activityRows(s: Snapshot, pulled: Pulled): Row[] {
  const commits = new Map<string, Commit>();
  for (const { commits: list } of [...s.branches, ...s.pulls]) {
    for (const c of list) commits.set(c.sha, c);
  }
  return s.activity.map((a) => {
    const commit = commits.get(a.after) ?? null;
    return {
      id: `activity-${a.id}`,
      at: seconds(a.at),
      who: a.actor,
      avatarUrl: a.avatarUrl,
      branch: a.branch,
      commit,
      ...describe(a, commit, pulled),
    };
  });
}

function describe(
  { kind, branch }: Activity,
  commit: Commit | null,
  pulled: Pulled,
): { action: Action; title: string } {
  switch (kind) {
    case "push":
      return {
        action: pulled(branch, commit) ? "Pulled" : "Pushed",
        title: commit?.title ?? `Pushed to ${branch}`,
      };
    case "force_push":
      return { action: "Force pushed", title: commit?.title ?? `Force pushed to ${branch}` };
    case "branch_creation":
      return { action: "Started", title: `New branch: ${branch}` };
    case "branch_deletion":
      return { action: "Deleted", title: `Deleted branch: ${branch}` };
    case "pr_merge":
    case "merge_queue_merge":
      return { action: "Accepted", title: commit?.title ?? `Merged into ${branch}` };
  }
}

/** A commit that several lists hold goes to the first: the default branch's. */
function commitRows(s: Snapshot, pulled: Pulled): Row[] {
  const lists = [
    ...[...s.branches].sort(
      (a, b) => Number(b.name === s.defaultBranch) - Number(a.name === s.defaultBranch),
    ),
    ...s.pulls.map((pull) => ({ name: laneKey(pull), commits: pull.commits })),
  ];
  const rows = new Map<string, Row>();
  for (const { name, commits } of lists) {
    for (const commit of commits) {
      if (rows.has(commit.sha)) continue;
      rows.set(commit.sha, {
        id: `commit-${commit.sha}`,
        at: seconds(commit.at),
        title: commit.title,
        who: commit.author,
        avatarUrl: commit.avatarUrl,
        branch: name,
        action: pulled(name, commit) ? "Pulled" : "Pushed",
        commit,
      });
    }
  }
  return [...rows.values()];
}

/**
 * The people who pushed in the hour before `now` (Unix seconds), most recent
 * first. Without an activity list, the authors of that hour's commits.
 */
export function workingNow(s: Snapshot, now: number): string[] {
  const pushes =
    s.activity.length > 0
      ? s.activity
          .filter(
            (a) => a.kind === "push" || a.kind === "force_push" || a.kind === "branch_creation",
          )
          .map((a) => ({ who: a.actor, at: seconds(a.at) }))
      : commitRows(s, () => false);
  const recent = pushes.filter((p) => now - p.at <= WORKING_SECS).sort((a, b) => b.at - a.at);
  return [...new Set(recent.map((p) => p.who))];
}
