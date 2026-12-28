import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as real from "../bridge";
import type { Snapshot } from "../model/types";
import * as demo from "./bridge";

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(async () => {
  await demo.unwatch();
  await demo.signOut();
  vi.useRealTimers();
});

test("demo bridge exports every name the real bridge exports", () => {
  // Fails `tsc` if a signature drifts from the real one.
  const typed: typeof real = demo;
  expect(Object.keys(typed).sort()).toEqual(Object.keys(real).sort());
});

test("demo sign-in shows a code and then lists sample repositories", async () => {
  expect(await demo.signedIn()).toBe(false);
  const prompt = await demo.signInStart();
  expect(prompt.userCode).toBeTruthy();

  const done = vi.fn();
  demo.signInWait().then(done);
  await vi.advanceTimersByTimeAsync(0);
  expect(done).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(3000);
  expect(done).toHaveBeenCalled();

  expect(await demo.signedIn()).toBe(true);
  expect((await demo.listRepos()).map((r) => r.name)).toContain("Git-Graph");
});

test("a cancelled demo sign-in is rejected", async () => {
  await demo.signInStart();
  const wait = expect(demo.signInWait()).rejects.toBe("cancelled");
  await demo.signInCancel();
  await wait;
  expect(await demo.signedIn()).toBe(false);
});

const newest = (s: Snapshot) => s.activity[0];

test("demo pushes a new commit every 4 seconds while watched", async () => {
  const fetched = vi.spyOn(globalThis, "fetch");
  const seen: Snapshot[] = [];
  const statuses: real.SyncStatus[] = [];
  const stop = await demo.onSnapshot((s) => seen.push(s));
  const stopStatus = await demo.onSyncStatus((s) => statuses.push(s));

  await demo.watch("sample-team", "Git-Graph");
  await vi.advanceTimersByTimeAsync(0);
  expect(seen).toHaveLength(1);
  expect(statuses[0]).toMatchObject({ owner: "sample-team", name: "Git-Graph", error: null });

  await vi.advanceTimersByTimeAsync(3999);
  expect(seen).toHaveLength(1);
  await vi.advanceTimersByTimeAsync(1);
  expect(seen).toHaveLength(2);
  expect(newest(seen[1]).id).not.toBe(newest(seen[0]).id);
  const branch = seen[1].branches.find((b) => b.name === newest(seen[1]).branch)!;
  expect(branch.commits[0].sha).toBe(newest(seen[1]).after);

  await vi.advanceTimersByTimeAsync(4000);
  expect(seen).toHaveLength(3);

  await demo.unwatch();
  await vi.advanceTimersByTimeAsync(20000);
  expect(seen).toHaveLength(3);
  expect(fetched).not.toHaveBeenCalled();
  stop();
  stopStatus();
});

test("sample branches are named as a developer would", async () => {
  const seen: Snapshot[] = [];
  const stop = await demo.onSnapshot((s) => seen.push(s));
  await demo.watch("sample-team", "Git-Graph");
  await vi.advanceTimersByTimeAsync(40000);
  stop();

  for (const s of seen) {
    for (const name of [...s.branches, ...s.activity.map((a) => ({ name: a.branch }))]) {
      expect(name.name).toMatch(/^(main|(feat|fix|chore)\/[a-z0-9-]+)$/);
    }
  }
});

test("says it shows sample data, and opens nothing on GitHub", async () => {
  const opened = vi.spyOn(window, "open");
  expect(document.body.textContent).toContain("Demo with sample data");
  await demo.openGithub("https://github.com/sample-team/Git-Graph/pull/1");
  expect(document.body.textContent).toContain("In the app, this opens GitHub.");
  expect(opened).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(4000);
  expect(document.body.textContent).toBe("Demo with sample data");
  await expect(demo.installUrl()).rejects.toBeTruthy();
});
