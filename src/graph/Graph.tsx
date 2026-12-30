import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { laneKey, type buildLanes } from "../model/lanes";
import type { Row } from "../model/rows";
import type { Commit, PullRequest } from "../model/types";
import { ago, clock, dayName, sameDay, shortDay } from "../screens/time";
import { layout, type Node } from "./layout";

type Props = {
  lanes: ReturnType<typeof buildLanes>;
  rows: Row[];
  /** In an order that holds still: moving one replays its entrance. */
  pulls: PullRequest[];
  /** How many are open, listed in `pulls` or not. */
  pullCount: number;
  /** Unix seconds. */
  now: number;
  /** The rows were made from commits, as GitHub gave no activity list. */
  fromCommits: boolean;
  empty: boolean;
  onReview: (pull: PullRequest) => void;
};

/** Room the hover card needs under a row before it opens above it instead. */
const CARD_HEIGHT = 200;

export default function Graph(props: Props) {
  const { lanes, rows, pulls, pullCount, now, fromCommits, empty, onReview } = props;
  const { paths, nodes, rowTops, pullTops, days, nowTop, textLeft, height } = layout(
    lanes,
    rows,
    pulls,
    now,
  );
  const scroller = useRef<HTMLDivElement>(null);
  const [scrolledBack, setScrolledBack] = useState(false);
  const [hovered, setHovered] = useState<{ id: string; above: boolean } | null>(null);
  const fresh = useFresh(rows);

  const rowNodes = nodes.filter((n) => n.kind === "row");
  const pullNodes = nodes.filter((n) => n.kind === "pull");
  const card = rows.findIndex((r) => r.id === hovered?.id);
  const colors = new Map([lanes.main, ...lanes.lanes].map((l) => [l.key, l.color]));

  function hover(id: string, row: HTMLElement) {
    const view = scroller.current!.getBoundingClientRect();
    const { top, bottom } = row.getBoundingClientRect();
    const above = bottom + CARD_HEIGHT > view.bottom && top - CARD_HEIGHT > view.top;
    setHovered({ id, above });
  }

  return (
    <div className="live-view">
      <div
        className="scroller"
        ref={scroller}
        onScroll={(e) => setScrolledBack(e.currentTarget.scrollTop > nowTop)}
      >
        <div
          className="graph"
          style={{ height, "--text": `${textLeft}px`, "--now": `${nowTop}px` } as CSSProperties}
        >
          <svg className="lanes" width={textLeft} role="img" aria-label="Branch graph">
            {paths.map((p) => (
              <path
                key={p.key}
                className="flow"
                d={p.d}
                stroke={p.color}
                strokeWidth={p.width}
                strokeDasharray={p.dash}
                style={flow(p.dash)}
              />
            ))}
            {pullNodes.map((n) => (
              <g key={n.key} stroke={n.color} strokeWidth="3">
                <path
                  className="flow"
                  d={`M${n.x + 10} ${n.y}H${textLeft - 14}`}
                  strokeDasharray="0 7"
                  style={flow("0 7")}
                />
                <circle className="pop" cx={n.x} cy={n.y} r="6" fill="var(--paper)" />
              </g>
            ))}
            {nodes
              .filter((n) => n.kind === "now")
              .map((n, i) => (
                <g key={n.key}>
                  <circle cx={n.x} cy={n.y} r="5" fill={i ? n.color : "var(--lane-1)"} />
                  <circle
                    className="ping"
                    cx={n.x}
                    cy={n.y}
                    r="6"
                    stroke={i ? n.color : "var(--lane-1)"}
                    strokeWidth="2"
                    style={{ animationDelay: `${i * 0.5}s` }}
                  />
                </g>
              ))}
          </svg>

          <span className="main-label">{lanes.main.label}</span>
          {empty ? (
            <p className="nothing">No commits yet</p>
          ) : (
            <h2>
              Pull requests{" "}
              {pullCount > 0 && (
                <span className="count">
                  {pullCount > pulls.length ? `${pulls.length} of ${pullCount}` : pullCount}
                </span>
              )}
            </h2>
          )}
          {!empty && pullCount === 0 && (
            <p className="nothing">You are all caught up. New requests will land here.</p>
          )}
          <ul>
            {pulls.map((pull, i) => (
              <Pull
                key={pull.number}
                pull={pull}
                top={pullTops[i]}
                index={i}
                color={pullNodes[i].color}
                now={now}
                onReview={onReview}
              />
            ))}
          </ul>

          {lanes.folded.length > 0 && (
            <span className="more" title={lanes.folded.join("\n")}>
              {lanes.folded.length} more {lanes.folded.length > 1 ? "branches" : "branch"}
            </span>
          )}
          <div className="now-line" />
          <span className="now-time">{clock(now)}</span>

          {days.map(({ at, top }) => (
            <h3 key={at} style={{ top }}>
              {dayName(at, now)}
            </h3>
          ))}
          <ul>
            {rows.map((row, i) => {
              const time = clock(row.at);
              const repeats =
                i > 0 && time === clock(rows[i - 1].at) && sameDay(row.at, rows[i - 1].at);
              return (
                <ActivityRow
                  key={row.id}
                  row={row}
                  node={rowNodes[i]}
                  top={rowTops[i]}
                  index={i}
                  fresh={fresh.has(row.id)}
                  time={repeats ? "" : time}
                  color={colors.get(row.branch) ?? "var(--muted)"}
                  action={fromCommits && row.action === "Pushed" ? "Committed" : row.action}
                  onHover={hover}
                  onLeave={() => setHovered(null)}
                />
              );
            })}
          </ul>
          {card >= 0 && rows[card].commit && (
            <Card
              id={`card-${rows[card].id}`}
              commit={rows[card].commit}
              who={rows[card].who}
              ago={ago(now - rows[card].at)}
              top={hovered!.above ? rowTops[card] : rowTops[card] + 46}
              above={hovered!.above}
            />
          )}
        </div>
      </div>
      {scrolledBack && (
        <button
          className="jump"
          onClick={() => {
            const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
            scroller.current?.scrollTo({ top: 0, behavior: still ? "auto" : "smooth" });
          }}
        >
          Jump to now
        </button>
      )}
    </div>
  );
}

/** Moves the dots up by whole gaps, so that the loop has no seam. */
const flow = (dash: string) => {
  const gap = Number(dash.split(" ")[1]);
  return { "--flow": `${gap * 2}px`, animationDuration: `${gap * 0.14}s` } as CSSProperties;
};

/**
 * The rows that have arrived on top since the last render with other rows. A
 * list with nothing in common with the last one is a new picture, not news.
 */
function useFresh(rows: Row[]): Set<string> {
  const known = useRef<string[]>([]);
  const ids = rows.map((r) => r.id);
  useEffect(() => {
    known.current = ids;
  });
  const before = new Set(known.current);
  const arrived = ids.findIndex((id) => before.has(id));
  return new Set(ids.slice(0, Math.max(arrived, 0)));
}

type PullProps = {
  pull: PullRequest;
  top: number;
  index: number;
  color: string;
  now: number;
  onReview: (pull: PullRequest) => void;
};

function Pull({ pull, top, index, color, now, onReview }: PullProps) {
  const created = Date.parse(pull.createdAt) / 1000;
  return (
    <li className="pull" style={{ top, animationDelay: `${index * 0.12}s` }}>
      <time dateTime={pull.createdAt} title={dayName(created, now)}>
        {sameDay(created, now) ? clock(created) : shortDay(created, now)}
      </time>
      <Avatar who={pull.author} url={pull.avatarUrl} style={{ background: color, color: "#fff" }} />
      <div className="words">
        <span className="title">{pull.title}</span>
        <span className="sub">
          {pull.sentBack ? (
            `Sent back by ${pull.sentBack.by}`
          ) : (
            <>
              {pull.author} wants to add{" "}
              <b style={{ color }}>{laneKey(pull)}</b>
            </>
          )}
        </span>
      </div>
      <ChecksNote checks={pull.checks} />
      <button
        className="review"
        aria-label={`Review ${pull.title}`}
        onClick={() => onReview(pull)}
      >
        Review
      </button>
    </li>
  );
}

function ChecksNote({ checks: { passed, failed, total } }: { checks: PullRequest["checks"] }) {
  if (total === 0) return null;
  if (failed > 0) {
    return (
      <span className="checks failed">
        {failed} {failed > 1 ? "checks" : "check"} failed
      </span>
    );
  }
  if (passed >= total) return <span className="checks">Checks passed</span>;
  return (
    <span className="checks">
      <svg width="44" height="8" aria-hidden="true">
        <path d="M4 4H42" />
      </svg>
      <span>{`Checking ${passed} of ${total}`}</span>
    </span>
  );
}

type RowProps = {
  row: Row;
  node: Node;
  top: number;
  index: number;
  fresh: boolean;
  time: string;
  color: string;
  action: string;
  onHover: (id: string, row: HTMLElement) => void;
  onLeave: () => void;
};

function ActivityRow(props: RowProps) {
  const { row, node, top, index, time, color, action, onHover, onLeave } = props;
  // How a row came in stays with it, or its animation would be cut short.
  const [entrance] = useState(() => ({
    fresh: props.fresh,
    delay: props.fresh ? "0s" : `${Math.min(index, 12) * 0.07}s`,
  }));
  const words: ReactNode = (
    <>
      <span className="words">
        <span className="title">{row.title}</span>
        <span className="sub">
          {row.who} <b style={{ color }}>{row.branch}</b>
        </span>
      </span>
      <span className="action">{action}</span>
    </>
  );
  return (
    <li
      className={entrance.fresh ? "row fresh" : "row"}
      style={{ top, animationDelay: entrance.delay }}
    >
      {time && <time dateTime={new Date(row.at * 1000).toISOString()}>{time}</time>}
      <Avatar
        who={row.who}
        url={row.avatarUrl}
        style={{ left: node.x - 14, borderColor: node.color, animationDelay: entrance.delay }}
      />
      {entrance.fresh && (
        <span className="ripple" style={{ left: node.x - 14, borderColor: node.color }} />
      )}
      {row.commit ? (
        <button
          className="line"
          aria-describedby={`card-${row.id}`}
          onMouseEnter={(e) => onHover(row.id, e.currentTarget)}
          onMouseLeave={onLeave}
          onFocus={(e) => onHover(row.id, e.currentTarget)}
          onBlur={onLeave}
          onKeyDown={(e) => e.key === "Escape" && onLeave()}
        >
          {words}
        </button>
      ) : (
        <div className="line">{words}</div>
      )}
    </li>
  );
}

type CardProps = { id: string; commit: Commit; who: string; ago: string; top: number; above: boolean };

function Card({ id, commit, who, ago, top, above }: CardProps) {
  const { changedFiles: files } = commit;
  return (
    <div
      id={id}
      role="tooltip"
      className={above ? "card above" : "card"}
      style={{ top }}
    >
      <div>
        <strong>{who}</strong> <span className="muted">{ago}</span>
      </div>
      <p className="message">{commit.title}</p>
      {commit.body && <p className="message body">{commit.body}</p>}
      <div className="muted">
        {files} {files === 1 ? "file" : "files"} changed{" "}
        <span className="added">+{commit.additions}</span>{" "}
        <span className="removed">−{commit.deletions}</span>
      </div>
    </div>
  );
}

/** The GitHub picture, or an initial without one. */
function Avatar({ who, url, style }: { who: string; url: string | null; style: CSSProperties }) {
  const [broken, setBroken] = useState<string>();
  return (
    <span className="avatar" style={style} aria-hidden="true">
      {url && url !== broken ? (
        <img src={url} alt="" onError={() => setBroken(url)} />
      ) : (
        [...who][0]?.toUpperCase()
      )}
    </span>
  );
}
