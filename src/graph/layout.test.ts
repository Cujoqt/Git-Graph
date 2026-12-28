import { expect, test } from "vitest";
import type { Lane } from "../model/lanes";
import type { Row } from "../model/rows";
import type { PullRequest } from "../model/types";
import { layout } from "./layout";

const NOW = new Date(2026, 11, 28, 14, 42).getTime() / 1000;

const lane = (key: string, waiting = false): Lane => ({
  key,
  label: key,
  color: `#${key}`,
  waiting,
  commits: [],
});
const lanes = (keys: string[], folded: string[] = [], waiting: string[] = []) => ({
  main: lane("main"),
  lanes: keys.map((k) => lane(k, waiting.includes(k))),
  folded,
});
const row = (branch: string, extra: Partial<Row> = {}): Row => ({
  id: `${branch}-${extra.at ?? ""}`,
  at: NOW - 60,
  title: "",
  who: "octo",
  avatarUrl: null,
  branch,
  action: "Pushed",
  commit: null,
  ...extra,
});
const pull = (headBranch: string, extra: Partial<PullRequest> = {}) =>
  ({ number: 1, headBranch, headOwner: "octo", fromFork: false, ...extra }) as PullRequest;

const xs = (l: ReturnType<typeof layout>, kind: string) =>
  l.nodes.filter((n) => n.kind === kind).map((n) => n.x);

test("layout puts main at 104 and lanes 30 apart from 134", () => {
  const l = layout(lanes(["a", "b", "c"]), ["main", "a", "b", "c"].map((b) => row(b)), [], NOW);
  expect(xs(l, "now")).toEqual([104, 134, 164, 194]);
  expect(xs(l, "row")).toEqual([104, 134, 164, 194]);
});

test("rows go down evenly, below the now line", () => {
  const l = layout(lanes([]), [row("main"), row("main"), row("main")], [], NOW);
  expect(l.rowTops[0]).toBeGreaterThan(l.nowTop);
  expect(l.rowTops[2] - l.rowTops[1]).toBe(56);
  expect(l.rowTops[1] - l.rowTops[0]).toBe(56);
  expect(l.height).toBeGreaterThan(l.rowTops[2] + 48);
});

test("a waiting lane leaves main at its pull request, drawn thin and dashed", () => {
  const l = layout(lanes(["a", "b"], [], ["a"]), [], [pull("a")], NOW);
  const node = l.nodes.find((n) => n.kind === "pull")!;
  expect(node).toMatchObject({ x: 104, y: l.pullTops[0] + 24, color: "#a" });
  expect(node.y).toBeLessThan(l.nowTop);
  const a = l.paths.find((p) => p.key === "lane:a")!;
  expect(a).toMatchObject({ width: 4, dash: "0 11" });
  expect(a.d.startsWith(`M104 ${node.y}`)).toBe(true);
  expect(l.paths.find((p) => p.key === "lane:b")).toMatchObject({
    width: 6,
    dash: "0 7",
    d: expect.stringMatching(`^M164 ${l.nowTop}V`),
  });
  // Only lanes with work of their own start at the now line.
  expect(xs(l, "now")).toEqual([104, 164]);
});

test("a fork's branch called main keeps off our main", () => {
  const fork = pull("main", { fromFork: true, headOwner: "mona" });
  const l = layout(lanes(["mona:main"], [], ["mona:main"]), [], [fork], NOW);
  expect(l.paths.find((p) => p.key === "lane:mona:main")?.d).toContain("134");
});

test("folded branches share one more lane, and unknown branches get no line", () => {
  const rows = [row("g"), row("deleted")];
  const folded = layout(lanes(["a"], ["g", "h"]), rows, [pull("g"), pull("h")], NOW);
  expect(xs(folded, "row")).toEqual([164, 164]);
  const more = folded.paths.filter((p) => p.key.startsWith("more:"));
  // The second pull request only joins the lane that the first one drew.
  expect(more).toHaveLength(2);
  expect(more.filter((p) => p.end)).toHaveLength(1);

  const none = layout(lanes(["a"]), rows, [], NOW);
  expect(xs(none, "row")).toEqual([164, 164]);
  expect(none.paths.filter((p) => p.d.includes("164"))).toEqual([]);
});

test("a lane ends where its branch was started", () => {
  const rows = [row("a"), row("a", { action: "Started", at: NOW - 90 })];
  const l = layout(lanes(["a", "b"]), rows, [], NOW);
  expect(l.paths.find((p) => p.key === "lane:a")?.end).toBe(false);
  expect(l.paths.find((p) => p.key === "lane:b")?.end).toBe(true);
  expect(l.paths.find((p) => p.key === "start:a")?.d).toMatch(/H104$/);
});

test("text stays clear of the last lane", () => {
  expect(layout(lanes(["a"]), [], [], NOW).textLeft).toBe(300);
  const six = layout(lanes(["a", "b", "c", "d", "e", "f"], ["g"]), [], [], NOW);
  expect(six.textLeft).toBeGreaterThan(314 + 14);
});

test("each earlier day gets a heading above its first row", () => {
  const day = 24 * 3600;
  const rows = [row("main"), row("main", { at: NOW - day }), row("main", { at: NOW - day - 60 })];
  const l = layout(lanes([]), rows, [], NOW);
  expect(l.days).toHaveLength(1);
  expect(l.days[0].at).toBe(NOW - day);
  expect(l.days[0].top).toBeGreaterThan(l.rowTops[0] + 48);
  expect(l.days[0].top).toBeLessThan(l.rowTops[1]);
  expect(l.rowTops[2] - l.rowTops[1]).toBe(56);
});

test("no two lines share a key, whatever the branches are called", () => {
  const names = ["past", "more", "a", "a-start"];
  const rows = [row("a", { action: "Started" })];
  const l = layout(lanes(names, ["g", "more-1"]), rows, [pull("g"), pull("more-1")], NOW);
  const keys = l.paths.map((p) => p.key);
  expect(new Set(keys).size).toBe(keys.length);
});

test("an empty repository has no main line", () => {
  expect(layout(lanes([]), [], [], NOW).paths).toEqual([]);
});
