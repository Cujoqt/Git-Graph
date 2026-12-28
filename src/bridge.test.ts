import { invoke } from "@tauri-apps/api/core";
import { beforeEach, expect, test, vi } from "vitest";
import { unwatch, watch } from "./bridge";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

/** Each call to Rust, left unanswered until the test settles it. */
let calls: { command: string; args: unknown; resolve: () => void; reject: () => void }[] = [];

beforeEach(() => {
  calls = [];
  vi.mocked(invoke).mockImplementation(
    (command, args) =>
      new Promise((resolve, reject) => {
        calls.push({ command, args, resolve: () => resolve(undefined), reject: () => reject("no") });
      }),
  );
});

const settled = () => new Promise((resolve) => setTimeout(resolve));

test("watch and unwatch reach Rust one at a time, in order, whatever the answers", async () => {
  const first = watch("octo", "a");
  const stopped = unwatch();
  const second = watch("octo", "b");
  const failed = expect(stopped).rejects.toBe("no");
  await settled();
  expect(calls.map((c) => c.command)).toEqual(["watch"]);

  calls[0].resolve();
  await settled();
  expect(calls.map((c) => c.command)).toEqual(["watch", "unwatch"]);

  calls[1].reject();
  await settled();
  expect(calls.map((c) => c.command)).toEqual(["watch", "unwatch", "watch"]);
  expect(calls[2].args).toEqual({ owner: "octo", name: "b" });

  calls[2].resolve();
  await Promise.all([first, second, failed]);
});
