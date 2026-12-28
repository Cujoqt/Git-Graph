// Stands in for ../bridge in the web demo (`vite build --mode demo`): the same
// calls, answered from sample data. Nothing here touches the network.
import type { Failure, Repo, SignInPrompt, SyncStatus } from "../bridge";
import type { Snapshot } from "../model/types";
import { pushed, repos, sample } from "./sample";

const SIGN_IN_MS = 3000;
const PUSH_MS = 4000;
const SAMPLE = "Demo with sample data";

const label = document.createElement("p");
label.setAttribute("role", "status");
label.textContent = SAMPLE;
label.style.cssText =
  "position:fixed;z-index:2;left:50%;top:17px;transform:translateX(-50%);margin:0;" +
  "padding:6px 14px;border-radius:999px;background:#171A21;color:#FFFFFF;" +
  "font-size:13px;white-space:nowrap";
document.body.append(label);

const now = () => Math.floor(Date.now() / 1000);

let signed = false;
/** Ends the sign-in under way, if there is one. */
let cancel: (() => void) | undefined;
let waiting: Promise<void> = Promise.resolve();

export const signedIn = async (): Promise<boolean> => signed;

export async function signInStart(): Promise<SignInPrompt> {
  cancel?.();
  waiting = new Promise<void>((done, fail) => {
    const timer = setTimeout(() => {
      signed = true;
      cancel = undefined;
      done();
    }, SIGN_IN_MS);
    cancel = () => {
      clearTimeout(timer);
      cancel = undefined;
      fail("cancelled" satisfies Failure);
    };
  });
  // Cancelled before anyone waits is not an error to report.
  waiting.catch(() => {});
  return { userCode: "DEMO-CODE", verificationUri: "https://github.com/login/device" };
}

export const signInWait = (): Promise<void> => waiting;

export async function signInCancel(): Promise<void> {
  cancel?.();
}

export async function signOut(): Promise<void> {
  cancel?.();
  signed = false;
}

export const listRepos = async (): Promise<Repo[]> => repos(now());

const snapshotHandlers = new Set<(snapshot: Snapshot) => void>();
const statusHandlers = new Set<(status: SyncStatus) => void>();
let timer: ReturnType<typeof setInterval> | undefined;

export async function watch(owner: string, name: string): Promise<void> {
  clearInterval(timer);
  let snapshot = sample(owner, name, now());
  let turn = 0;
  const send = () => {
    for (const handle of snapshotHandlers) handle(snapshot);
    for (const handle of statusHandlers) handle({ owner, name, lastOkAt: now(), error: null });
  };
  send();
  timer = setInterval(() => {
    snapshot = pushed(snapshot, turn++, now());
    send();
  }, PUSH_MS);
}

export async function unwatch(): Promise<void> {
  clearInterval(timer);
}

export async function onSnapshot(handle: (snapshot: Snapshot) => void): Promise<() => void> {
  snapshotHandlers.add(handle);
  return () => void snapshotHandlers.delete(handle);
}

export async function onSyncStatus(handle: (status: SyncStatus) => void): Promise<() => void> {
  statusHandlers.add(handle);
  return () => void statusHandlers.delete(handle);
}

/** Rejects, so that the picker offers no link to GitHub. */
export const installUrl = (): Promise<string> => Promise.reject("failed" satisfies Failure);

export async function openGithub(_url: string): Promise<void> {
  label.textContent = "Demo with sample data. In the app, this opens GitHub.";
  // It is wider than the gap it sits in, so it does not stay.
  setTimeout(() => (label.textContent = SAMPLE), 4000);
}
