import { act, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as bridge from "../bridge";
import { buildLanes } from "../model/lanes";
import type { Activity, Commit, PullRequest, Snapshot } from "../model/types";
import Live from "./Live";

vi.mock("../bridge");

const NOW = new Date(2026, 11, 28, 14, 42).getTime() / 1000;
const repo: bridge.Repo = {
  owner: "octo",
  name: "graph",
  private: false,
  defaultBranch: "main",
  pushedAt: null,
};
const at = (secondsAgo: number) => new Date((NOW - secondsAgo) * 1000).toISOString();

const commit = (sha: string, extra: Partial<Commit> = {}): Commit => ({
  sha,
  title: `Title of ${sha}`,
  body: "",
  author: "ines",
  avatarUrl: null,
  at: at(180),
  parents: [],
  additions: 48,
  deletions: 4,
  changedFiles: 2,
  ...extra,
});
const activity = (id: number, extra: Partial<Activity> = {}): Activity => ({
  id,
  kind: "push",
  branch: "alerts",
  actor: "ines",
  avatarUrl: null,
  at: at(180),
  after: "a1",
  ...extra,
});
const pull = (extra: Partial<PullRequest> = {}): PullRequest => ({
  number: 7,
  title: "Draw the lanes",
  body: "",
  author: "tomas",
  avatarUrl: null,
  headBranch: "lanes",
  headOwner: "octo",
  fromFork: false,
  headSha: "p1",
  createdAt: at(5000),
  commitCount: 1,
  checks: { passed: 2, failed: 0, total: 3 },
  files: [],
  sentBack: null,
  commits: [],
  ...extra,
});
const snapshot = (extra: Partial<Snapshot> = {}): Snapshot => ({
  owner: "octo",
  name: "graph",
  defaultBranch: "main",
  branches: [
    { name: "main", commits: [commit("m1", { at: at(9000) })] },
    { name: "alerts", commits: [commit("a1", { title: "Retry when busy", body: "Tries three times." })] },
  ],
  pulls: [pull()],
  pullCount: extra.pulls?.length ?? 1,
  activity: [activity(1)],
  fetchedAt: NOW,
  ...extra,
});

let sendSnapshot: (s: Snapshot) => void;
let sendStatus: (s: bridge.SyncStatus) => void;
const stopSnapshot = vi.fn();
const stopStatus = vi.fn();
const onLeave = vi.fn();
const onSignedOut = vi.fn();

beforeEach(() => {
  vi.resetAllMocks();
  vi.useFakeTimers({ now: NOW * 1000 });
  vi.mocked(bridge.onSnapshot).mockImplementation(async (handle) => {
    sendSnapshot = (s) => act(() => handle(s));
    return stopSnapshot;
  });
  vi.mocked(bridge.onSyncStatus).mockImplementation(async (handle) => {
    sendStatus = (s) => act(() => handle(s));
    return stopStatus;
  });
  vi.mocked(bridge.watch).mockResolvedValue();
  vi.mocked(bridge.unwatch).mockResolvedValue();
  vi.mocked(bridge.openGithub).mockResolvedValue();
  vi.mocked(bridge.signOut).mockResolvedValue();
});
afterEach(() => {
  vi.useRealTimers();
});

const status = (extra: Partial<bridge.SyncStatus> = {}): bridge.SyncStatus => ({
  owner: "octo",
  name: "graph",
  lastOkAt: NOW,
  error: null,
  ...extra,
});

async function show() {
  let view!: ReturnType<typeof render>;
  await act(async () => {
    view = render(<Live repo={repo} onLeave={onLeave} onSignedOut={onSignedOut} />);
  });
  return view;
}
const click = (name: string | RegExp) =>
  act(async () => {
    fireEvent.click(screen.getByRole("button", { name }));
  });
const header = () => screen.getByRole("banner").textContent;

test("listens to both events before it asks for a watch", async () => {
  let ready!: (stop: () => void) => void;
  vi.mocked(bridge.onSyncStatus).mockReturnValue(new Promise((resolve) => (ready = resolve)));
  await show();
  expect(bridge.watch).not.toHaveBeenCalled();
  await act(async () => ready(stopStatus));
  expect(bridge.watch).toHaveBeenCalledWith("octo", "graph");
});

test("leaving stops listening and watching", async () => {
  const view = await show();
  await act(async () => view.unmount());
  expect(stopSnapshot).toHaveBeenCalledTimes(1);
  expect(stopStatus).toHaveBeenCalledTimes(1);
  expect(bridge.unwatch).toHaveBeenCalledTimes(1);
});

test("leaving before the listeners are ready never starts a watch", async () => {
  let ready!: (stop: () => void) => void;
  vi.mocked(bridge.onSyncStatus).mockReturnValue(new Promise((resolve) => (ready = resolve)));
  const view = await show();
  view.unmount();
  await act(async () => ready(stopStatus));
  expect(bridge.watch).not.toHaveBeenCalled();
  expect(stopStatus).toHaveBeenCalled();
});

test("strict mode ends with one live watch", async () => {
  await act(async () => {
    render(
      <StrictMode>
        <Live repo={repo} onLeave={onLeave} onSignedOut={onSignedOut} />
      </StrictMode>,
    );
  });
  expect(bridge.watch).toHaveBeenCalledTimes(1);
});

test("a watch that cannot start can be tried again", async () => {
  vi.mocked(bridge.watch).mockRejectedValueOnce("failed");
  await show();
  expect(screen.getByRole("alert").textContent).toBe("Something went wrong talking to GitHub.");
  await click("Try again");
  expect(bridge.watch).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("lists pull requests with a Review button", async () => {
  await show();
  sendSnapshot(snapshot());
  expect(screen.getByRole("heading", { name: "Pull requests 1" })).toBeTruthy();
  expect(screen.getByText("Draw the lanes")).toBeTruthy();
  expect(screen.getByText(/tomas wants to add/)).toBeTruthy();
  expect(screen.getByText("Checking 2 of 3")).toBeTruthy();
  await click("Review Draw the lanes");
  expect(bridge.openGithub).toHaveBeenCalledWith("https://github.com/octo/graph/pull/7");
});

test("says how many pull requests there are when not all are listed", async () => {
  await show();
  sendSnapshot(snapshot({ pulls: [pull(), pull({ number: 8 })], pullCount: 57 }));
  expect(screen.getByRole("heading", { name: "Pull requests 2 of 57" })).toBeTruthy();
});

test("pull requests that could not be read are not a clean slate", async () => {
  await show();
  sendSnapshot(snapshot({ branches: [], activity: [], pulls: [], pullCount: 2 }));
  expect(screen.getByRole("heading", { name: "Pull requests 0 of 2" })).toBeTruthy();
  expect(screen.queryByText(/all caught up|No commits yet/)).toBeNull();
});

test("says where the pull request is when the browser will not open", async () => {
  vi.mocked(bridge.openGithub).mockRejectedValue("no");
  await show();
  sendSnapshot(snapshot());
  await click(/^Review/);
  expect(screen.getByRole("alert").textContent).toBe(
    "Could not open the browser. Go to https://github.com/octo/graph/pull/7",
  );
});

test.each([
  [{ passed: 3, failed: 0, total: 3 }, "Checks passed"],
  [{ passed: 1, failed: 1, total: 3 }, "1 check failed"],
  [{ passed: 0, failed: 2, total: 2 }, "2 checks failed"],
])("checks %o read %s", async (checks, words) => {
  await show();
  sendSnapshot(snapshot({ pulls: [pull({ checks })] }));
  expect(screen.getByText(words)).toBeTruthy();
});

test("a pull request that was sent back says so", async () => {
  await show();
  sendSnapshot(snapshot({ pulls: [pull({ sentBack: { by: "maya", at: at(60) } })] }));
  expect(screen.getByText("Sent back by maya")).toBeTruthy();
});

test("hover shows message and lines changed", async () => {
  await show();
  sendSnapshot(snapshot());
  const row = screen.getByRole("button", { name: /Retry when busy/ });
  expect(screen.queryByRole("tooltip")).toBeNull();
  fireEvent.mouseEnter(row);
  const card = screen.getByRole("tooltip");
  expect(card.textContent).toContain("Tries three times.");
  expect(card.textContent).toContain("3 minutes ago");
  expect(card.textContent).toContain("2 files changed");
  expect(card.textContent).toContain("+48");
  expect(card.textContent).toContain("−4");
  fireEvent.mouseLeave(row);
  expect(screen.queryByRole("tooltip")).toBeNull();

  act(() => row.focus());
  expect(screen.getByRole("tooltip")).toBeTruthy();
  fireEvent.keyDown(row, { key: "Escape" });
  expect(screen.queryByRole("tooltip")).toBeNull();
});

test('no pull requests shows "You are all caught up. New requests will land here."', async () => {
  await show();
  sendSnapshot(snapshot({ pulls: [] }));
  expect(screen.getByText("You are all caught up. New requests will land here.")).toBeTruthy();
});

test('empty repository shows "No commits yet"', async () => {
  await show();
  sendSnapshot(snapshot({ branches: [{ name: "main", commits: [] }], pulls: [], activity: [] }));
  expect(screen.getByText("No commits yet")).toBeTruthy();
  expect(screen.queryByText(/all caught up/)).toBeNull();
  expect(bridge.unwatch).not.toHaveBeenCalled();
  sendSnapshot(snapshot());
  expect(screen.queryByText("No commits yet")).toBeNull();
  expect(screen.getByText("Retry when busy")).toBeTruthy();
});

test("without an activity list the rows are commits, not pushes", async () => {
  await show();
  sendSnapshot(snapshot({ activity: [] }));
  expect(screen.getByText("Retry when busy")).toBeTruthy();
  expect(screen.getAllByText("Committed")).toHaveLength(2);
  expect(screen.queryByText("Pushed")).toBeNull();
});

test('offline keeps rows and shows "Offline. Last updated 2 minutes ago"', async () => {
  await show();
  expect(header()).toContain("Loading the graph…");
  sendSnapshot(snapshot());
  sendStatus(status({ lastOkAt: NOW - 4 }));
  expect(header()).toContain("Updated 4 seconds ago");
  sendStatus(status({ lastOkAt: NOW - 120, error: "offline" }));
  expect(header()).toContain("Offline. Last updated 2 minutes ago");
  expect(screen.getByText("Retry when busy")).toBeTruthy();
  act(() => void vi.advanceTimersByTime(60_000));
  expect(header()).toContain("Offline. Last updated 3 minutes ago");
  sendStatus(status({ lastOkAt: NOW + 60 }));
  expect(header()).toContain("Updated just now");
});

test("offline before anything loaded says so", async () => {
  await show();
  sendStatus(status({ lastOkAt: null, error: "offline" }));
  expect(header()).toContain("Offline. Nothing loaded yet");
});

test("an answer that makes no sense is not called offline", async () => {
  await show();
  sendStatus(status({ lastOkAt: NOW - 120, error: "failed" }));
  expect(header()).toContain("GitHub gave an unexpected answer. Last updated 2 minutes ago");
});

test("a rate limit shows the age of the graph", async () => {
  await show();
  sendStatus(status({ lastOkAt: NOW - 120, error: "rateLimited" }));
  expect(header()).toContain("GitHub asked the app to slow down. Last updated 2 minutes ago");
});

test('gone leaves with "That repository is no longer available."', async () => {
  await show();
  sendStatus(status({ error: "gone" }));
  expect(onLeave).toHaveBeenCalledWith("That repository is no longer available.");
});

test("signed out returns to sign-in", async () => {
  await show();
  sendStatus(status({ error: "signedOut" }));
  expect(onSignedOut).toHaveBeenCalledWith("You were signed out. Sign in again.");
});

test("ignores events about another repository", async () => {
  await show();
  sendStatus(status({ name: "other", error: "gone" }));
  sendStatus(status({ owner: "other", error: "signedOut" }));
  sendSnapshot(snapshot({ name: "other" }));
  expect(onLeave).not.toHaveBeenCalled();
  expect(onSignedOut).not.toHaveBeenCalled();
  expect(screen.queryByText("Retry when busy")).toBeNull();
});

test("says how many people are working now", async () => {
  await show();
  sendSnapshot(snapshot());
  expect(screen.getByText("1 working now")).toBeTruthy();
  sendSnapshot(snapshot({ activity: [activity(1, { at: at(7200) })] }));
  expect(screen.getByText("Nobody working now")).toBeTruthy();
});

test("a lane keeps its colour when others come and go, even after leaving", async () => {
  const branches = ["b1", "b2", "b3", "b4", "b5", "b6"];
  const list = branches.map((branch, i) => activity(i + 1, { branch, at: at(100 + i) }));
  const colour = (branch: string) => screen.getAllByText(branch)[0].style.color;
  const view = await show();
  sendSnapshot(snapshot({ activity: list, pulls: [] }));
  const before = branches.map(colour);
  expect(new Set(before).size).toBe(6);

  // One that had to step past a taken colour would choose another when alone.
  const alone = (i: number) => snapshot({ activity: [list[i]], pulls: [] });
  const moved = branches.findIndex((_, i) => {
    const { color } = buildLanes(alone(i), NOW).lanes[0];
    const probe = document.createElement("i");
    probe.style.color = color;
    return probe.style.color !== before[i];
  });
  expect(moved).toBeGreaterThanOrEqual(0);
  view.unmount();
  await show();
  sendSnapshot(alone(moved));
  expect(colour(branches[moved])).toBe(before[moved]);
});

test("signing out goes back to sign-in", async () => {
  await show();
  await click("Sign out");
  expect(bridge.signOut).toHaveBeenCalled();
  expect(onSignedOut).toHaveBeenCalledWith(undefined);
});

test("a sign-out that leaves the saved sign-in behind says so", async () => {
  vi.mocked(bridge.signOut).mockRejectedValue("notRemoved");
  await show();
  await click("Sign out");
  expect(onSignedOut).toHaveBeenCalledWith(
    "You were signed out, but the saved sign-in could not be removed from this computer.",
  );
});

test("a sign-out that did not happen stays here and says so", async () => {
  vi.mocked(bridge.signOut).mockRejectedValue(new Error("no answer"));
  await show();
  await click("Sign out");
  expect(onSignedOut).not.toHaveBeenCalled();
  expect(screen.getByRole("alert").textContent).toBe("Could not sign out. Try again.");
});

test("only rows that arrive later drop in", async () => {
  await show();
  sendSnapshot(snapshot());
  expect(document.querySelectorAll(".row.fresh")).toHaveLength(0);
  sendSnapshot(
    snapshot({ activity: [activity(2, { kind: "branch_creation", branch: "new" }), activity(1)] }),
  );
  const fresh = [...document.querySelectorAll(".row.fresh")];
  expect(fresh.map((r) => r.textContent)).toEqual([expect.stringContaining("New branch: new")]);
});

test("the title goes back to the picker", async () => {
  await show();
  await click(/pick another repository/);
  expect(onLeave).toHaveBeenCalledWith();
});

test("scrolling back past the present offers a way to it", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  await show();
  sendSnapshot(snapshot());
  const scroller = document.querySelector<HTMLElement>(".scroller")!;
  const scrollTo = vi.fn();
  scroller.scrollTo = scrollTo;
  expect(screen.queryByRole("button", { name: "Jump to now" })).toBeNull();
  scroller.scrollTop = 600;
  fireEvent.scroll(scroller);
  await click("Jump to now");
  expect(scrollTo).toHaveBeenCalledWith({ top: 0, behavior: "auto" });
  vi.unstubAllGlobals();
});

test("pull requests keep their places, newest first, whichever was updated last", async () => {
  const first = pull({ number: 1, title: "Oldest", createdAt: at(9000) });
  const second = pull({ number: 2, title: "Twin", createdAt: at(5000) });
  const third = pull({ number: 3, title: "Other twin", createdAt: at(5000) });
  await show();
  sendSnapshot(snapshot({ pulls: [first, second, third] }));
  const items = () => [...document.querySelectorAll<HTMLElement>(".pull")];
  const before = items();
  const tops = before.map((li) => li.style.top);
  expect(before.map((li) => li.querySelector(".title")!.textContent)).toEqual([
    "Other twin",
    "Twin",
    "Oldest",
  ]);
  const moved: Node[] = [];
  const watcher = new MutationObserver(() => {});
  watcher.observe(before[0].parentElement!, { childList: true });
  sendSnapshot(snapshot({ pulls: [third, second, first] }));
  for (const change of watcher.takeRecords()) moved.push(...change.addedNodes);
  expect(moved).toEqual([]);
  expect(items()).toEqual(before);
  expect(items().map((li) => li.style.top)).toEqual(tops);
});

test("a failed sign-out does not take over the watch's Try again", async () => {
  vi.mocked(bridge.watch).mockRejectedValueOnce("failed");
  vi.mocked(bridge.signOut).mockRejectedValue(new Error("no answer"));
  await show();
  await click("Sign out");
  expect(screen.getAllByRole("alert").map((a) => a.textContent)).toEqual([
    "Something went wrong talking to GitHub.",
    "Could not sign out. Try again.",
  ]);
  await click("Try again");
  expect(bridge.watch).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("alert").textContent).toBe("Could not sign out. Try again.");
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
});

test("going offline is announced from an element that was already there", async () => {
  await show();
  const live = screen.getByRole("status");
  expect(live.textContent).toBe("");
  sendStatus(status({ error: "offline" }));
  expect(screen.getByRole("status")).toBe(live);
  expect(live.textContent).toBe("Offline.");
  sendStatus(status());
  expect(screen.getByRole("status")).toBe(live);
  expect(live.textContent).toBe("");
});
