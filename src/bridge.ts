// Every call the screens make out of the web view. No answer carries a token.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Snapshot } from "./model/types";

export type SignInPrompt = { userCode: string; verificationUri: string };

export type Repo = {
  owner: string;
  name: string;
  private: boolean;
  defaultBranch: string;
  pushedAt: string | null;
};

/** What a rejected call carries. */
export type Failure =
  | "signedOut"
  | "signedOutNotRemoved"
  | "offline"
  | "rateLimited"
  | "expired"
  | "denied"
  | "cancelled"
  | "notSaved"
  | "notRemoved"
  | "failed";

export const signedIn = () => invoke<boolean>("signed_in");
export const signInStart = () => invoke<SignInPrompt>("sign_in_start");
export const signInWait = () => invoke<void>("sign_in_wait");
export const signInCancel = () => invoke<void>("sign_in_cancel");
export const signOut = () => invoke<void>("sign_out");
export const listRepos = () => invoke<Repo[]>("list_repos");
export type SyncStatus = {
  /** The repository this is about. */
  owner: string;
  name: string;
  /** Unix seconds; `null` until a poll has worked. */
  lastOkAt: number | null;
  /** After `signedOut` or `gone` the watch has ended. */
  error: "offline" | "failed" | "keychain" | "rateLimited" | "signedOut" | "gone" | null;
};

/** Settles with the latest `watch` or `unwatch`. */
let lastWatchCall: Promise<unknown> = Promise.resolve();

/** Rust runs commands in no set order, so each waits for the one before. */
function inTurn<T>(call: () => Promise<T>): Promise<T> {
  const next = lastWatchCall.then(
    () => call(),
    () => call(),
  );
  lastWatchCall = next;
  return next;
}

/** Polls a repository, replacing any watch under way. Listen first. */
export const watch = (owner: string, name: string) =>
  inTurn(() => invoke<void>("watch", { owner, name }));
export const unwatch = () => inTurn(() => invoke<void>("unwatch"));
/** A new picture of the watched repository, sent only when something changed. */
export const onSnapshot = (handle: (snapshot: Snapshot) => void): Promise<UnlistenFn> =>
  listen<Snapshot>("snapshot", (event) => handle(event.payload));
/** Sent after every poll. */
export const onSyncStatus = (handle: (status: SyncStatus) => void): Promise<UnlistenFn> =>
  listen<SyncStatus>("sync-status", (event) => handle(event.payload));
/** The GitHub page that chooses which repositories the app can see. */
export const installUrl = () => invoke<string>("install_url");
/** Opens a github.com address in the browser; the app allows no other. */
export const openGithub = (url: string) => openUrl(url);
