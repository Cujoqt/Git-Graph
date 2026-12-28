import { useEffect, useMemo, useRef, useState } from "react";
import * as bridge from "../bridge";
import Graph from "../graph/Graph";
import { buildLanes } from "../model/lanes";
import { buildRows, workingNow } from "../model/rows";
import type { PullRequest, Snapshot } from "../model/types";
import { describe } from "./messages";
import { ago, useNow } from "./time";

type Props = {
  repo: bridge.Repo;
  onLeave: (message?: string) => void;
  onSignedOut: (message?: string) => void;
};

/** The lane colours last drawn for each repository, so that they hold still. */
const laneColours = new Map<string, ReadonlyMap<string, string>>();

/** Watches one repository; give it a `key` so that another starts afresh. */
export default function Live({ repo, onLeave, onSignedOut }: Props) {
  const { owner, name } = repo;
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [status, setStatus] = useState<bridge.SyncStatus | null>(null);
  const [problem, setProblem] = useState<string>();
  /** Why the watch could not start. */
  const [stuck, setStuck] = useState<string>();
  const [attempt, setAttempt] = useState(0);
  const [signingOut, setSigningOut] = useState(false);
  // The watch must not restart because the parent passed new functions.
  const leave = useRef({ onLeave, onSignedOut });
  useEffect(() => {
    leave.current = { onLeave, onSignedOut };
  });

  useEffect(() => {
    let here = true;
    const ours = (event: { owner: string; name: string }) =>
      here && event.owner === owner && event.name === name;
    const listeners = [
      bridge.onSnapshot((next) => {
        if (ours(next)) setSnapshot(next);
      }),
      bridge.onSyncStatus((next) => {
        if (!ours(next)) return;
        setStatus(next);
        if (next.error === "gone") {
          leave.current.onLeave("That repository is no longer available.");
        } else if (next.error === "signedOut") {
          leave.current.onSignedOut(describe("signedOut"));
        }
      }),
    ];
    // The first snapshot is lost unless both are listening by then.
    Promise.all(listeners)
      .then(() => (here ? bridge.watch(owner, name) : undefined))
      .catch((failure) => {
        if (here) setStuck(describe(failure));
      });
    return () => {
      here = false;
      for (const listener of listeners) {
        listener.then(
          (stop) => stop(),
          () => {},
        );
      }
      bridge.unwatch().catch(() => {});
    };
  }, [owner, name, attempt]);

  async function signOut() {
    setSigningOut(true);
    setProblem(undefined);
    try {
      await bridge.signOut();
      onSignedOut(undefined);
    } catch (failure) {
      // Signed out all the same, though the next start would sign in again.
      if (failure === "notRemoved") return onSignedOut(describe(failure));
      setSigningOut(false);
      setProblem("Could not sign out. Try again.");
    }
  }

  function review(pull: PullRequest) {
    const url = `https://github.com/${owner}/${name}/pull/${pull.number}`;
    setProblem(undefined);
    bridge
      .openGithub(url)
      .catch(() => setProblem(`Could not open the browser. Go to ${url}`));
  }

  return (
    <main className="live">
      <header>
        <h1>
          <button
            title={`${owner}/${name}`}
            aria-label={`${name}, pick another repository`}
            onClick={() => onLeave()}
          >
            <span>{name}</span>
            <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
              <path d="M3 5l4 4 4-4" fill="none" stroke="currentColor" strokeWidth="2" />
            </svg>
          </button>
        </h1>
        <Freshness status={status} loadedAt={snapshot?.fetchedAt ?? null} />
        <div className="end">
          {snapshot && <Working snapshot={snapshot} />}
          <button className="quiet" disabled={signingOut} onClick={signOut}>
            Sign out
          </button>
        </div>
      </header>
      {stuck && (
        <p className="problem">
          <span role="alert">{stuck}</span>{" "}
          <button
            onClick={() => {
              setStuck(undefined);
              setAttempt((n) => n + 1);
            }}
          >
            Try again
          </button>
        </p>
      )}
      {problem && (
        <p className="problem" role="alert">
          {problem}
        </p>
      )}
      {snapshot && <Picture snapshot={snapshot} onReview={review} />}
    </main>
  );
}

type FreshnessProps = { status: bridge.SyncStatus | null; loadedAt: number | null };

/** How old the graph is, and why if it is not being renewed. */
function Freshness({ status, loadedAt }: FreshnessProps) {
  const now = useNow(1);
  const at = status?.lastOkAt ?? loadedAt;
  const age = at === null ? null : ago(now - at);
  const trouble =
    status?.error === "offline"
      ? "Offline."
      : status?.error === "rateLimited"
        ? "GitHub asked the app to slow down."
        : "";
  const words = trouble
    ? age === null
      ? " Nothing loaded yet"
      : ` Last updated ${age}`
    : age === null
      ? "Loading the graph…"
      : `Updated ${age}`;
  return (
    <span className="muted">
      {/* Only this part is announced, as the age changes all the time. It is
          always here, since a new element may not be announced. */}
      <span role="status">{trouble}</span>
      {words}
    </span>
  );
}

function Working({ snapshot }: { snapshot: Snapshot }) {
  const now = useNow(10);
  const people = workingNow(snapshot, now);
  return (
    <span className="working" title={people.join("\n") || undefined}>
      <span className="hops" aria-hidden="true">
        {people.slice(0, 6).map((who, i) => (
          <i
            key={who}
            style={{ background: `var(--lane-${i + 1})`, animationDelay: `${i * 0.14}s` }}
          />
        ))}
      </span>
      <span>{people.length === 0 ? "Nobody working now" : `${people.length} working now`}</span>
    </span>
  );
}

type PictureProps = { snapshot: Snapshot; onReview: (pull: PullRequest) => void };

function Picture({ snapshot, onReview }: PictureProps) {
  const now = useNow(10);
  const repository = `${snapshot.owner}/${snapshot.name}`;
  const lanes = useMemo(
    () => buildLanes(snapshot, now, laneColours.get(repository)),
    [snapshot, now, repository],
  );
  const rows = useMemo(() => buildRows(snapshot), [snapshot]);
  // They come by latest update, which would move them about under the pointer.
  const pulls = useMemo(
    () =>
      [...snapshot.pulls].sort(
        (a, b) => Date.parse(b.createdAt) - Date.parse(a.createdAt) || b.number - a.number,
      ),
    [snapshot],
  );
  useEffect(() => {
    laneColours.set(repository, new Map(lanes.lanes.map((lane) => [lane.key, lane.color])));
  }, [lanes, repository]);

  return (
    <Graph
      lanes={lanes}
      rows={rows}
      pulls={pulls}
      now={now}
      fromCommits={snapshot.activity.length === 0}
      empty={rows.length === 0 && pulls.length === 0}
      onReview={onReview}
    />
  );
}
