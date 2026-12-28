import { expect, test } from "vitest";
import { buildLanes } from "./lanes";
import type { Activity, Commit, PullRequest, Snapshot } from "./types";

const NOW = Date.parse("2026-12-28T12:00:00Z") / 1000;
const HOUR = 3600;
const COLOURS = ["#1F57D6", "#0B7A55", "#A8267A", "#5B3FC4", "#0A7685", "#A4550A"];

const ago = (seconds: number) => new Date((NOW - seconds) * 1000).toISOString();

function commit(sha: string, age = HOUR): Commit {
  return {
    sha,
    title: sha,
    body: "",
    author: "octo",
    avatarUrl: null,
    at: ago(age),
    parents: [],
    additions: 1,
    deletions: 0,
    changedFiles: 1,
  };
}

let nextId = 0;
function push(branch: string, age: number, kind: Activity["kind"] = "push"): Activity {
  return { id: ++nextId, kind, branch, actor: "octo", avatarUrl: null, at: ago(age), after: "" };
}

function pull(headBranch: string, extra: Partial<PullRequest> = {}): PullRequest {
  return {
    number: ++nextId,
    title: headBranch,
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
    commits: [commit(`${headBranch}-1`)],
    ...extra,
  };
}

function snapshot(activity: Activity[], extra: Partial<Snapshot> = {}): Snapshot {
  const names = [...new Set(activity.map((a) => a.branch).filter((b) => b !== "main"))];
  return {
    owner: "octo",
    name: "graph",
    defaultBranch: "main",
    branches: [
      { name: "main", commits: [commit("m2"), commit("m1")] },
      ...names.map((name) => ({ name, commits: [commit(`${name}-1`), commit("m1")] })),
    ],
    pulls: [],
    // Newest first, as GitHub lists it.
    activity: [...activity].sort((a, b) => b.at.localeCompare(a.at)),
    fetchedAt: NOW,
    ...extra,
  };
}

const keys = (s: Snapshot) => buildLanes(s, NOW).lanes.map((lane) => lane.key);

test("main is its own lane and lanes hold only their own commits", () => {
  const { main, lanes, folded } = buildLanes(snapshot([push("dots", HOUR)]), NOW);
  expect(main.key).toBe("main");
  expect(main.waiting).toBe(false);
  expect(main.commits.map((c) => c.sha)).toEqual(["m2", "m1"]);
  expect(lanes.map((l) => l.commits.map((c) => c.sha))).toEqual([["dots-1"]]);
  expect(folded).toEqual([]);
});

test("an empty repository has an empty main lane", () => {
  const { main, lanes } = buildLanes(snapshot([], { branches: [] }), NOW);
  expect(main.commits).toEqual([]);
  expect(lanes).toEqual([]);
});

test("six lanes then fold", () => {
  const activity = [1, 2, 3, 4, 5, 6, 7, 8].map((i) => push(`b${i}`, i * 60));
  const { lanes, folded } = buildLanes(snapshot(activity), NOW);
  expect(lanes.map((l) => l.key)).toEqual(["b1", "b2", "b3", "b4", "b5", "b6"]);
  expect(folded).toEqual(["b7", "b8"]);
  expect(new Set(lanes.map((l) => l.color))).toEqual(new Set(COLOURS));
});

test("push older than 7 days with no pull request is dropped", () => {
  const week = 7 * 24 * HOUR;
  const s = snapshot([push("fresh", week - 60), push("stale", week + 60), push("asked", week * 2)], {
    pulls: [pull("asked", { createdAt: ago(week * 2) })],
  });
  expect(keys(s)).toEqual(["asked", "fresh"]);
  expect(buildLanes(s, NOW).folded).toEqual([]);
});

test("a deleted branch is dropped", () => {
  const s = snapshot([push("done", 120), push("done", 60, "branch_deletion")]);
  expect(keys(s)).toEqual([]);
});

test("open pull request lanes are waiting and come first", () => {
  const s = snapshot([push("newest", 10), push("dots", HOUR)], { pulls: [pull("dots")] });
  const { lanes } = buildLanes(s, NOW);
  expect(lanes.map((l) => [l.key, l.waiting])).toEqual([
    ["dots", true],
    ["newest", false],
  ]);
  expect(lanes[0].commits.map((c) => c.sha)).toEqual(["dots-1"]);
});

test("pull requests are ordered by latest push", () => {
  const s = snapshot([push("old", 2 * HOUR), push("new", 60)], {
    pulls: [pull("old"), pull("new")],
  });
  expect(keys(s)).toEqual(["new", "old"]);
});

test("fork main does not join our main", () => {
  const fork = pull("main", { fromFork: true, headOwner: "someone", commits: [commit("f1")] });
  const { main, lanes } = buildLanes(snapshot([], { pulls: [fork] }), NOW);
  expect(main.commits.map((c) => c.sha)).toEqual(["m2", "m1"]);
  expect(lanes.map((l) => [l.key, l.label])).toEqual([["someone:main", "someone:main"]]);
  expect(lanes[0].commits.map((c) => c.sha)).toEqual(["f1"]);
});

test("a pull request from main itself adds no second main lane", () => {
  expect(keys(snapshot([], { pulls: [pull("main")] }))).toEqual([]);
});

test("a branch keeps its colour when another appears", () => {
  const colour = (s: Snapshot, key: string) =>
    buildLanes(s, NOW).lanes.find((l) => l.key === key)?.color;
  const before = [push("dots", 2 * HOUR)];
  const alone = colour(snapshot(before), "dots");
  expect(COLOURS).toContain(alone);
  // Many names, so that some hash to the colour already taken.
  for (let i = 0; i < 40; i++) {
    const s = snapshot([...before, push(`other-${i}`, 60)]);
    expect(colour(s, "dots")).toBe(alone);
    expect(colour(s, `other-${i}`)).not.toBe(alone);
  }
});
