import { useCallback, useEffect, useState } from "react";
import * as bridge from "./bridge";
import Live from "./screens/Live";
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

  const signedOut = useCallback((message?: string) => setScreen({ at: "signIn", message }), []);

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
      return (
        <Live
          key={`${screen.repo.owner}/${screen.repo.name}`}
          repo={screen.repo}
          onLeave={(notice) => setScreen({ at: "repos", notice })}
          onSignedOut={signedOut}
        />
      );
  }
}
