// Which branches get a lane of their own, and in what colour.
import type { Activity, Commit, PullRequest, Snapshot } from "./types";

export type Lane = {
  key: string;
  label: string;
  color: string;
  /** Has an open pull request. */
  waiting: boolean;
  /** Newest first, without those already on the default branch. */
  commits: Commit[];
};

const INK = "#171A21";
const COLOURS = ["#1F57D6", "#0B7A55", "#A8267A", "#5B3FC4", "#0A7685", "#A4550A"];
const MAX_LANES = 6;
const RECENT_SECS = 7 * 24 * 60 * 60;

type Candidate = Omit<Lane, "color"> & {
  /** Unix seconds of the latest push. */
  pushed: number;
  /** Unix seconds of the earliest sign of it, which decides who picks a colour first. */
  seen: number;
};

const seconds = (at: string) => Date.parse(at) / 1000;

/** A fork's branch is `owner:branch`, so it never meets ours of the same name. */
export const laneKey = (pull: PullRequest) =>
  pull.fromFork ? `${pull.headOwner}:${pull.headBranch}` : pull.headBranch;

/**
 * `now` is in Unix seconds. Pass the colours of the last lanes drawn for this
 * repository as `previous`, by lane key, and those lanes keep them.
 */
export function buildLanes(
  s: Snapshot,
  now: number,
  previous?: ReadonlyMap<string, string>,
): { main: Lane; lanes: Lane[]; folded: string[] } {
  const commitsOf = new Map(s.branches.map((b) => [b.name, b.commits]));
  const mainCommits = commitsOf.get(s.defaultBranch) ?? [];
  const onMain = new Set(mainCommits.map((c) => c.sha));
  const own = (commits: Commit[]) => commits.filter((c) => !onMain.has(c.sha));

  // By branch, newest first.
  const activity = new Map<string, Activity[]>();
  for (const a of s.activity) {
    const list = activity.get(a.branch);
    if (list) list.push(a);
    else activity.set(a.branch, [a]);
  }

  const candidates = new Map<string, Candidate>();
  for (const pull of s.pulls) {
    const key = laneKey(pull);
    // A pull request out of the default branch already has the main line.
    if (key === s.defaultBranch || candidates.has(key)) continue;
    // Our activity says nothing about a fork's branches.
    const ours = pull.fromFork ? [] : (activity.get(pull.headBranch) ?? []);
    candidates.set(key, {
      key,
      label: key,
      waiting: true,
      commits: own(pull.commits),
      pushed: ours.length > 0 ? seconds(ours[0].at) : latest(pull),
      seen: Math.min(seconds(pull.createdAt), ...ours.map((a) => seconds(a.at))),
    });
  }
  for (const [branch, list] of activity) {
    if (branch === s.defaultBranch || candidates.has(branch)) continue;
    const pushed = seconds(list[0].at);
    if (list[0].kind === "branch_deletion" || now - pushed > RECENT_SECS) continue;
    candidates.set(branch, {
      key: branch,
      label: branch,
      waiting: false,
      commits: own(commitsOf.get(branch) ?? []),
      pushed,
      seen: seconds(list[list.length - 1].at),
    });
  }

  const ordered = [...candidates.values()].sort(
    (a, b) => Number(b.waiting) - Number(a.waiting) || b.pushed - a.pushed,
  );
  const shown = ordered.slice(0, MAX_LANES);
  const colors = pickColours(shown, previous);
  return {
    main: {
      key: s.defaultBranch,
      label: s.defaultBranch,
      color: INK,
      waiting: false,
      commits: mainCommits,
    },
    lanes: shown.map(({ key, label, waiting, commits }) => ({
      key,
      label,
      waiting,
      commits,
      color: colors.get(key)!,
    })),
    folded: ordered.slice(MAX_LANES).map((c) => c.label),
  };
}

function latest(pull: PullRequest): number {
  return seconds(pull.commits[0]?.at ?? pull.createdAt);
}

/**
 * Lanes keep their previous colour. The others start from their key's hash and
 * step past colours in use. In both, the longest-standing lanes pick first.
 */
function pickColours(
  lanes: Candidate[],
  previous?: ReadonlyMap<string, string>,
): Map<string, string> {
  const colors = new Map<string, string>();
  const taken = new Set<string>();
  const take = (key: string, color: string) => {
    colors.set(key, color);
    taken.add(color);
  };
  const eldestFirst = [...lanes].sort((a, b) => a.seen - b.seen || a.key.localeCompare(b.key));
  for (const { key } of eldestFirst) {
    const kept = previous?.get(key);
    if (kept !== undefined && !taken.has(kept)) take(key, kept);
  }
  // There are as many colours as lanes, so a free one is always found.
  for (const { key } of eldestFirst) {
    if (colors.has(key)) continue;
    let i = hash(key) % COLOURS.length;
    while (taken.has(COLOURS[i])) i = (i + 1) % COLOURS.length;
    take(key, COLOURS[i]);
  }
  return colors;
}

/** FNV-1a. */
function hash(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  return h >>> 0;
}
