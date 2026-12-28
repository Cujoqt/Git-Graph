import type { Failure } from "../bridge";

const messages: Record<Failure, string> = {
  signedOut: "You were signed out. Sign in again.",
  signedOutNotRemoved:
    "You were signed out, but the saved sign-in could not be removed from this computer.",
  offline: "Could not reach GitHub.",
  rateLimited: "GitHub is asking the app to wait. Try again in a few minutes.",
  expired: "That code expired.",
  denied: "The sign-in was cancelled on GitHub.",
  cancelled: "The sign-in was stopped.",
  notSaved:
    "Your sign-in could not be saved on this computer, so you will have to sign in again next time.",
  notRemoved: "You were signed out, but the saved sign-in could not be removed from this computer.",
  failed: "Something went wrong talking to GitHub.",
};

/** The sentence for a rejected bridge call. */
export function describe(failure: unknown): string {
  return messages[failure as Failure] ?? messages.failed;
}
