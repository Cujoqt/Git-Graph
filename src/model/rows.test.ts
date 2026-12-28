import { expect, test } from "vitest";
import { buildRows, workingNow } from "./rows";
import type { Activity, Commit, PullRequest, Snapshot } from "./types";

const NOW = Date.parse("2026-12-28T12:00:00Z") / 1000;
const HOUR = 3600;

const ago = (seconds: number) => new Date((NOW - seconds) * 1000).toISOString();

function commit(sha: string, extra: Partial<Commit> = {}): Commit {
  return {
    sha,
    title: `title of ${sha}`,
    body: "",
    author: "octo",
    avatarUrl: null,
    at: ago(HOUR),
    parents: [],
    additions: 1,
    deletions: 0,
    changedFiles: 1,
    ...extra,
  };
}

let nextId = 0;
function activity(branch: string, extra: Partial<Activity> = {}): Activity {
  return {
    id: ++nextId,
    kind: "push",
    branch,
    actor: "octo",
    avatarUrl: null,
    at: ago(60),
    after: "",
    ...extra,
  };
}

function pull(headBranch: string, extra: Partial<PullRequest> = {}): PullRequest {
  return {
    number: ++nextId,
    title: `pull of ${headBranch}`,
    body: "",
    author: "mona",
    avatarUrl: null,
    headBranch,
    headOwner: "octo",
    fromFork: false,
    headSha: "",
    createdAt: ago(HOUR),
    commitCount: 1,
    checks: { passed: 0, failed: 0, total: 0 },
    files: [],
    sentBack: null,
    commits: [],
    ...extra,
  };
}

function snapshot(extra: Partial<Snapshot> = {}): Snapshot {
  return {
    owner: "octo",
    name: "graph",
    defaultBranch: "main",
    branches: [{ name: "main", commits: [commit("m2", { parents: ["m1"] }), commit("m1")] }],
    pulls: [],
    pullCount: 0,
    activity: [],
    fetchedAt: NOW,
    ...extra,
  };
}

/** A snapshot with `main` and one branch called `work`. */
function withWork(commits: Commit[], extra: Partial<Snapshot> = {}): Snapshot {
  const main = snapshot().branches[0];
  return snapshot({ branches: [main, { name: "work", commits }], ...extra });
}

test("push takes the head commit's title", () => {
  const head = commit("w1", { parents: ["m2"] });
  const s = withWork([head], {
    activity: [activity("work", { id: 7, actor: "mona", avatarUrl: "face", after: "w1" })],
  });
  expect(buildRows(s)).toEqual([
    {
      id: "activity-7",
      at: NOW - 60,
      title: "title of w1",
      who: "mona",
      avatarUrl: "face",
      branch: "work",
      action: "Pushed",
      commit: head,
    },
  ]);
});

test("finds a head commit that only a pull request holds", () => {
  const s = snapshot({
    pulls: [pull("old", { commits: [commit("p1")] })],
    activity: [activity("old", { after: "p1" })],
  });
  expect(buildRows(s)[0].title).toBe("title of p1");
});

test('new branch reads "New branch: <name>"', () => {
  const s = withWork([], {
    activity: [activity("work", { kind: "branch_creation", after: "m2" })],
  });
  expect(buildRows(s)[0]).toMatchObject({ title: "New branch: work", action: "Started" });
});

test("merging main into a branch is Pulled", () => {
  const merge = commit("w2", { parents: ["w1", "m2"] });
  const s = withWork([merge], { activity: [activity("work", { after: "w2" })] });
  expect(buildRows(s)[0]).toMatchObject({ action: "Pulled", title: "title of w2" });
});

test("a first commit on top of main is not Pulled", () => {
  const s = withWork([commit("w1", { parents: ["m2"] })], {
    activity: [activity("work", { after: "w1" })],
  });
  expect(buildRows(s)[0].action).toBe("Pushed");
});

test("merging another branch into a fresh one is not Pulled", () => {
  const s = withWork([commit("w1", { parents: ["m2", "other"] })], {
    activity: [activity("work", { after: "w1" })],
  });
  expect(buildRows(s)[0].action).toBe("Pushed");
});

test("a merge commit pushed to main is not Pulled", () => {
  const main = [commit("m3", { parents: ["m2", "m1"] }), commit("m2"), commit("m1")];
  const s = snapshot({
    branches: [{ name: "main", commits: main }],
    activity: [activity("main", { after: "m3" })],
  });
  expect(buildRows(s)[0].action).toBe("Pushed");
});

test("pull request merge is Accepted", () => {
  const s = snapshot({
    activity: [
      activity("main", { kind: "pr_merge", after: "m2", at: ago(10) }),
      activity("main", { kind: "merge_queue_merge", after: "gone", at: ago(20) }),
    ],
  });
  expect(buildRows(s).map((r) => [r.action, r.title])).toEqual([
    ["Accepted", "title of m2"],
    ["Accepted", "Merged into main"],
  ]);
});

test("force pushes and deletions say so", () => {
  const s = snapshot({
    activity: [
      activity("work", { kind: "force_push", after: "gone", at: ago(10) }),
      activity("old", { kind: "branch_deletion", after: "0".repeat(40), at: ago(20) }),
    ],
  });
  expect(buildRows(s).map((r) => [r.action, r.title, r.commit])).toEqual([
    ["Force pushed", "Force pushed to work", null],
    ["Deleted", "Deleted branch: old", null],
  ]);
});

test("a commit no longer fetched still makes a row", () => {
  const s = snapshot({ activity: [activity("work", { after: "gone" })] });
  expect(buildRows(s)[0]).toMatchObject({
    title: "Pushed to work",
    action: "Pushed",
    commit: null,
  });
});

test("changes requested adds Sent back", () => {
  const sentBack = { by: "hubot", at: ago(30) };
  const s = snapshot({
    pulls: [pull("work", { number: 4, sentBack })],
    activity: [activity("work", { at: ago(60) }), activity("work", { at: ago(10) })],
  });
  const rows = buildRows(s);
  expect(rows.map((r) => r.action)).toEqual(["Pushed", "Sent back", "Pushed"]);
  expect(rows[1]).toEqual({
    id: "sent-back-4",
    at: NOW - 30,
    title: "pull of work",
    who: "hubot",
    avatarUrl: null,
    branch: "work",
    action: "Sent back",
    commit: null,
  });
});

test("a fork's branch is named after its owner", () => {
  const s = snapshot({
    pulls: [
      pull("main", {
        headOwner: "mona",
        fromFork: true,
        sentBack: { by: "octo", at: ago(30) },
      }),
    ],
  });
  expect(buildRows(s).find((r) => r.action === "Sent back")?.branch).toBe("mona:main");
});

test("without activity, rows come from the commits, each once", () => {
  const shared = commit("m1", { at: ago(300) });
  const s = snapshot({
    branches: [
      { name: "main", commits: [shared] },
      {
        name: "work",
        commits: [
          commit("w2", { parents: ["w1", "m1"], at: ago(100), author: "mona", avatarUrl: "face" }),
          shared,
        ],
      },
    ],
    pulls: [
      pull("work", { commits: [commit("w2"), commit("w1", { at: ago(200) })] }),
      pull("fix", { headOwner: "hubot", fromFork: true, commits: [commit("f1", { at: ago(50) })] }),
    ],
  });
  const rows = buildRows(s);
  expect(rows.map((r) => [r.commit?.sha, r.branch, r.action])).toEqual([
    ["f1", "hubot:fix", "Pushed"],
    ["w2", "work", "Pulled"],
    ["w1", "work", "Pushed"],
    ["m1", "main", "Pushed"],
  ]);
  expect(rows[1]).toMatchObject({
    id: "commit-w2",
    at: NOW - 100,
    title: "title of w2",
    who: "mona",
    avatarUrl: "face",
  });
});

test("an empty repository has no rows and nobody working", () => {
  const s = snapshot({ branches: [] });
  expect(buildRows(s)).toEqual([]);
  expect(workingNow(s, NOW)).toEqual([]);
});

test("working now counts each person once, within 3600 seconds", () => {
  const s = snapshot({
    activity: [
      activity("work", { actor: "octo", at: ago(10) }),
      activity("work", { actor: "mona", at: ago(20), kind: "force_push" }),
      activity("main", { actor: "octo", at: ago(30) }),
      activity("new", { actor: "hubot", at: ago(HOUR), kind: "branch_creation" }),
      activity("work", { actor: "late", at: ago(HOUR + 1) }),
    ],
  });
  expect(workingNow(s, NOW)).toEqual(["octo", "mona", "hubot"]);
});

test("accepting or deleting is not pushing", () => {
  const s = snapshot({
    activity: [
      activity("main", { actor: "mona", kind: "pr_merge" }),
      activity("main", { actor: "mona", kind: "merge_queue_merge" }),
      activity("old", { actor: "hubot", kind: "branch_deletion" }),
    ],
  });
  expect(workingNow(s, NOW)).toEqual([]);
});

test("without activity, working now goes by recent commits", () => {
  const s = withWork([
    commit("w2", { author: "mona", at: ago(60) }),
    commit("w1", { author: "late", at: ago(HOUR + 1) }),
  ]);
  // main's commits are exactly an hour old.
  expect(workingNow(s, NOW)).toEqual(["mona", "octo"]);
});
