import { useEffect, useRef, useState } from "react";
import * as bridge from "../bridge";
import { describe } from "./messages";

type Props = {
  onSignedIn: (notice?: string) => void;
  /** Why the user was sent back to this screen. */
  message?: string;
};

export default function SignIn({ onSignedIn, message }: Props) {
  const [prompt, setPrompt] = useState<bridge.SignInPrompt | null>(null);
  const [starting, setStarting] = useState(false);
  const [problem, setProblem] = useState(message);
  const [expired, setExpired] = useState(false);
  // Numbers each attempt, so the answer to a replaced one is ignored.
  const attempt = useRef(0);

  useEffect(
    () => () => {
      attempt.current += 1;
      bridge.signInCancel().catch(() => {});
    },
    [],
  );

  async function start() {
    const mine = ++attempt.current;
    setStarting(true);
    setProblem(undefined);
    setExpired(false);
    try {
      const next = await bridge.signInStart();
      if (mine !== attempt.current) return;
      setPrompt(next);
      setStarting(false);
      await bridge.signInWait();
      if (mine === attempt.current) onSignedIn(undefined);
    } catch (failure) {
      if (mine !== attempt.current) return;
      // Signed in all the same, so carry on and say what was lost.
      if (failure === "notSaved") return onSignedIn(describe(failure));
      setPrompt(null);
      setStarting(false);
      setExpired(failure === "expired");
      setProblem(describe(failure));
    }
  }

  async function open({ userCode, verificationUri }: bridge.SignInPrompt) {
    setProblem(undefined);
    // Copy first, while the click still allows it. The code stays on screen,
    // so a refused copy costs only some typing.
    const copied = navigator.clipboard?.writeText(userCode).catch(() => {});
    try {
      await copied;
      await bridge.openGithub(verificationUri);
    } catch {
      setProblem(`Could not open the browser. Go to ${verificationUri} and enter the code.`);
    }
  }

  return (
    <main className="sign-in">
      <BranchArt />
      <section>
        <h1 className="wordmark">Git-Graph</h1>
        {prompt ? (
          <>
            <p>Enter this code on github.com:</p>
            <p className="code">{prompt.userCode}</p>
            <button className="primary" onClick={() => open(prompt)}>
              Copy code and open GitHub
            </button>
            <p className="muted">Waiting for GitHub. The code works for 15 minutes.</p>
          </>
        ) : (
          <>
            <p className="lead">
              Watch your branches, commits and pull requests move on one live graph.
            </p>
            <button className="primary" disabled={starting} onClick={start}>
              {expired ? "Get a new code" : "Sign in with GitHub"}
            </button>
            <p className="muted">
              You choose which repositories the app can see. Your sign-in stays on this computer.
            </p>
          </>
        )}
        {problem && (
          <p className="problem" role="alert">
            {problem}
          </p>
        )}
      </section>
    </main>
  );
}

function BranchArt() {
  return (
    <svg className="art" viewBox="0 0 360 560" aria-hidden="true">
      <g fill="none" strokeWidth="10" strokeLinecap="round" strokeDasharray="0 18">
        <path d="M90 20V540" stroke="var(--ink)" />
        <path d="M90 470C90 430 170 430 170 390V210C170 170 90 170 90 130" stroke="var(--lane-1)" />
        <path d="M90 390C90 350 240 350 240 310V120C240 90 250 80 250 40" stroke="var(--lane-2)" />
        <path d="M170 330C170 290 310 290 310 250V70" stroke="var(--lane-3)" />
      </g>
      <g fill="var(--paper)" strokeWidth="6">
        <circle cx="90" cy="130" r="11" stroke="var(--lane-1)" />
        <circle cx="250" cy="40" r="11" stroke="var(--lane-2)" />
        <circle cx="310" cy="70" r="11" stroke="var(--lane-3)" />
        <circle cx="90" cy="470" r="11" stroke="var(--ink)" />
      </g>
    </svg>
  );
}
