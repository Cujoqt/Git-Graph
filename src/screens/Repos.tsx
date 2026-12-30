import { useCallback, useEffect, useRef, useState } from "react";
import * as bridge from "../bridge";
import { describe } from "./messages";
import { ago } from "./time";
import { useSignOut } from "./useSignOut";

type Props = {
  onWatch: (repo: bridge.Repo) => void;
  onSignedOut: (message?: string) => void;
  notice?: string;
};

export default function Repos({ onWatch, onSignedOut, notice }: Props) {
  const [repos, setRepos] = useState<bridge.Repo[] | null>(null);
  const [problem, setProblem] = useState<string>();
  const [search, setSearch] = useState("");
  const [installUrl, setInstallUrl] = useState<string>();
  /** Kept apart from `problem`, which offers to load the list again. */
  const [signOutProblem, setSignOutProblem] = useState<string>();
  const { signingOut, signOut } = useSignOut(onSignedOut, setSignOutProblem);
  // Only the latest load may change the screen.
  const latest = useRef(0);

  const load = useCallback(async () => {
    const mine = ++latest.current;
    setProblem(undefined);
    try {
      const found = await bridge.listRepos();
      if (mine === latest.current) setRepos(found);
    } catch (failure) {
      if (mine !== latest.current) return;
      if (failure === "signedOut" || failure === "signedOutNotRemoved") {
        onSignedOut(describe(failure));
      } else {
        setProblem(describe(failure));
      }
    }
  }, [onSignedOut]);

  useEffect(() => {
    load();
    // The user comes back to the window after changing the list on GitHub.
    window.addEventListener("focus", load);
    return () => {
      latest.current += 1;
      window.removeEventListener("focus", load);
    };
  }, [load]);

  useEffect(() => {
    bridge.installUrl().then(setInstallUrl, () => {});
  }, []);

  const wanted = search.trim().toLowerCase();
  const shown = repos?.filter((r) => `${r.owner}/${r.name}`.toLowerCase().includes(wanted));
  const severalOwners = new Set(repos?.map((r) => r.owner)).size > 1;

  return (
    <main className="repos">
      <header>
        <h1>Pick a repository</h1>
        <button className="quiet" disabled={signingOut} onClick={signOut}>
          Sign out
        </button>
      </header>
      <p className="muted">
        These are the ones you allowed. Switch between them any time from the graph's title.
      </p>
      {notice && (
        <p className="problem" role="status">
          {notice}
        </p>
      )}
      {signOutProblem && (
        <p className="problem" role="alert">
          {signOutProblem}
        </p>
      )}
      <input
        type="search"
        aria-label="Search"
        placeholder="Search"
        value={search}
        onChange={(e) => setSearch(e.target.value)}
      />
      {problem && (
        <p className="problem">
          <span role="alert">{problem}</span> <button onClick={load}>Try again</button>
        </p>
      )}
      {!repos && !problem && <p className="muted">Loading your repositories…</p>}
      {repos?.length === 0 && <p>No repositories yet. Allow some on GitHub to see them here.</p>}
      {!!repos?.length && shown?.length === 0 && <p>No repository matches that search.</p>}
      <ul>
        {shown?.map((repo) => {
          const name = severalOwners ? `${repo.owner}/${repo.name}` : repo.name;
          return (
            <li key={`${repo.owner}/${repo.name}`}>
              <RepoIcon />
              <div>
                <span className="name">{name}</span>
                <span className="muted">
                  {repo.private ? "Private" : "Public"}. {pushed(repo.pushedAt, Date.now())}
                </span>
              </div>
              <button aria-label={`Watch ${name}`} onClick={() => onWatch(repo)}>
                Watch
              </button>
            </li>
          );
        })}
      </ul>
      {installUrl && (
        <a
          href={installUrl}
          onClick={(e) => {
            // The web view must not navigate away from the app.
            e.preventDefault();
            bridge
              .openGithub(installUrl)
              .catch(() => setProblem(`Could not open the browser. Go to ${installUrl}`));
          }}
        >
          Add or remove repositories on GitHub
        </a>
      )}
    </main>
  );
}

/** "pushed 3 hours ago", from GitHub's time and the current one in ms. */
export function pushed(at: string | null, now: number): string {
  if (!at) return "never pushed";
  const seconds = (now - Date.parse(at)) / 1000;
  return seconds < 60 ? "pushed just now" : `pushed ${ago(seconds)}`;
}

function RepoIcon() {
  return (
    <svg className="icon" viewBox="0 0 24 32" aria-hidden="true">
      <g fill="none" strokeWidth="4" strokeLinecap="round" strokeDasharray="0 6">
        <path d="M6 3V29" stroke="var(--ink)" />
        <path d="M6 24C6 18 18 20 18 12V3" stroke="var(--lane-1)" />
      </g>
    </svg>
  );
}
