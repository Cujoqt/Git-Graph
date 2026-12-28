// Where everything on the graph goes, in CSS pixels from its top left corner.
import { laneKey, type buildLanes } from "../model/lanes";
import type { Row } from "../model/rows";
import type { PullRequest } from "../model/types";
import { sameDay } from "../screens/time";

export type Path = {
  /** Prefixed by what the line is, as a branch can have any name. */
  key: string;
  d: string;
  color: string;
  width: number;
  dash: string;
  /** Runs off the bottom of the graph. */
  end: boolean;
};

export type Node = {
  key: string;
  /** Where a lane meets the present, a pull request leaves main, or a row's avatar sits. */
  kind: "now" | "pull" | "row";
  x: number;
  y: number;
  color: string;
};

export type Layout = {
  paths: Path[];
  /** The row nodes are in the order of the rows, and the pull nodes of the pulls. */
  nodes: Node[];
  rowTops: number[];
  pullTops: number[];
  /** A heading above the first row of each day but today. */
  days: { at: number; top: number }[];
  nowTop: number;
  textLeft: number;
  height: number;
};

export const ROW_HEIGHT = 48;
const MAIN_X = 104;
const FIRST_LANE_X = 134;
const LANE_GAP = 30;
const PITCH = 56;
const TOP = 42;
const FIRST_PULL = 62;
const DAY_HEIGHT = 44;
/** Past the bottom of any window: lanes run off the edge, which cuts them. */
const BEYOND = 3000;
const MUTED = "#5C6475";

const FLOWING = { width: 6, dash: "0 7" };
const WAITING = { width: 4, dash: "0 11" };
const JOINING = { width: 4, dash: "0 9" };

/** `now` is in Unix seconds. */
export function layout(
  { main, lanes, folded }: ReturnType<typeof buildLanes>,
  rows: Row[],
  pulls: PullRequest[],
  now = Date.now() / 1000,
): Layout {
  const pullTops = pulls.map((_, i) => FIRST_PULL + i * PITCH);
  // Room for the empty message when there are none.
  const nowTop = FIRST_PULL + Math.max(pulls.length, 2) * PITCH + 22;

  const rowTops: number[] = [];
  const days: Layout["days"] = [];
  let y = nowTop + 24;
  let day = now;
  for (const { at } of rows) {
    if (!sameDay(at, day)) {
      days.push({ at, top: y });
      y += DAY_HEIGHT;
      day = at;
    }
    rowTops.push(y);
    y += PITCH;
  }
  const height = y + PITCH;
  const bottom = height + BEYOND;

  const spots = new Map([[main.key, { x: MAIN_X, color: main.color }]]);
  lanes.forEach(({ key, color }, i) => spots.set(key, { x: FIRST_LANE_X + i * LANE_GAP, color }));
  // Folded branches share a lane. Those without any, such as deleted ones, use
  // its place, but no line is drawn for them.
  const rest = { x: FIRST_LANE_X + lanes.length * LANE_GAP, color: MUTED };
  const spot = (key: string) => spots.get(key) ?? rest;
  const restUsed = folded.length > 0 || rows.some((r) => !spots.has(r.branch));
  const lastX = restUsed ? rest.x : rest.x - LANE_GAP;

  const paths: Path[] = [
    { key: "main:past", d: `M${MAIN_X} ${TOP}V${nowTop}`, color: MUTED, width: 4, dash: "0 10", end: false },
    { key: "main:line", d: `M${MAIN_X} ${nowTop}V${bottom}`, color: main.color, ...FLOWING, end: true },
  ];
  // An empty repository has no history to draw.
  if (rows.length === 0 && pulls.length === 0) paths.length = 0;
  const nodes: Node[] = [
    { key: main.key, kind: "now", x: MAIN_X, y: nowTop, color: main.color },
  ];

  const pullKeys = pulls.map(laneKey);
  const leave = (i: number, x: number) => {
    const from = pullTops[i] + ROW_HEIGHT / 2;
    const turn = from + 18;
    return `M${MAIN_X} ${from}V${from + 8}Q${MAIN_X} ${turn} ${MAIN_X + 10} ${turn}H${x - 10}Q${x} ${turn} ${x} ${turn + 10}`;
  };

  for (const { key, color, waiting } of lanes) {
    const { x } = spot(key);
    const style = waiting ? WAITING : FLOWING;
    const asked = pullKeys.indexOf(key);
    const head = asked >= 0 ? leave(asked, x) : `M${x} ${nowTop}`;
    if (asked < 0) nodes.push({ key, kind: "now", x, y: nowTop, color });

    const started = rows.findIndex((r) => r.branch === key && r.action === "Started");
    if (started < 0) {
      paths.push({ key: `lane:${key}`, d: `${head}V${bottom}`, color, ...style, end: true });
      continue;
    }
    // Back to main in the gap under the row that says it was started.
    const turn = rowTops[started] + ROW_HEIGHT + 4;
    paths.push(
      { key: `lane:${key}`, d: `${head}V${turn - 10}`, color, ...style, end: false },
      {
        key: `start:${key}`,
        d: `M${x} ${turn - 10}Q${x} ${turn} ${x - 10} ${turn}H${MAIN_X}`,
        color,
        ...JOINING,
        end: false,
      },
    );
  }

  if (folded.length > 0) {
    const asked = pullKeys.flatMap((key, i) => (folded.includes(key) ? [i] : []));
    const head = asked.length > 0 ? leave(asked[0], rest.x) : `M${rest.x} ${nowTop}`;
    paths.push({ key: "more:line", d: `${head}V${bottom}`, color: MUTED, ...WAITING, end: true });
    for (const i of asked.slice(1)) {
      paths.push({ key: `more:${i}`, d: leave(i, rest.x), color: MUTED, ...WAITING, end: false });
    }
  }

  pulls.forEach((pull, i) =>
    nodes.push({
      key: `pull-${pull.number}`,
      kind: "pull",
      x: MAIN_X,
      y: pullTops[i] + ROW_HEIGHT / 2,
      color: spot(pullKeys[i]).color,
    }),
  );
  rows.forEach((row, i) =>
    nodes.push({ key: row.id, kind: "row", y: rowTops[i] + ROW_HEIGHT / 2, ...spot(row.branch) }),
  );

  return {
    paths,
    nodes,
    rowTops,
    pullTops,
    days,
    nowTop,
    textLeft: Math.max(300, lastX + LANE_GAP),
    height,
  };
}
