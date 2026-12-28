import { useCallback, useEffect, useState } from "react";
import * as bridge from "./bridge";
import Repos from "./screens/Repos";
import SignIn from "./screens/SignIn";

type Screen =
  | { at: "loading" }
  | { at: "signIn"; message?: string }
  | { at: "repos"; notice?: string }
  | { at: "watching"; repo: bridge.Repo };

export default function App() {
  const [screen, setScreen] = useState<Screen>({ at: "loading" });

  useEffect(() => {
    bridge.signedIn().then(
      (yes) => setScreen({ at: yes ? "repos" : "signIn" }),
      () => setScreen({ at: "signIn" }),
    );
  }, []);

  const signedOut = useCallback((message: string) => setScreen({ at: "signIn", message }), []);

  switch (screen.at) {
    case "loading":
      return null;
    case "signIn":
      return (
        <SignIn
          message={screen.message}
          onSignedIn={(notice) => setScreen({ at: "repos", notice })}
        />
      );
    case "repos":
      return (
        <Repos
          notice={screen.notice}
          onSignedOut={signedOut}
          onWatch={(repo) => setScreen({ at: "watching", repo })}
        />
      );
    case "watching":
      // Stands in until the live graph screen exists.
      return (
        <main className="repos">
          <h1>
            {screen.repo.owner}/{screen.repo.name}
          </h1>
          <p className="muted">The live graph is not built yet.</p>
          <button onClick={() => setScreen({ at: "repos" })}>Pick another repository</button>
        </main>
      );
  }
}
