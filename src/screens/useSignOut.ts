import { useState } from "react";
import * as bridge from "../bridge";
import { describe } from "./messages";

/** Signing out, for a screen's button. `setProblem` gets why it did not work. */
export function useSignOut(
  onSignedOut: (message?: string) => void,
  setProblem: (problem?: string) => void,
) {
  const [signingOut, setSigningOut] = useState(false);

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

  return { signingOut, signOut };
}
