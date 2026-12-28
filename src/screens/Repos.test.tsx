import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import * as bridge from "../bridge";
import Repos, { pushed } from "./Repos";

vi.mock("../bridge");

const installUrl = "https://github.com/apps/livegitgraph/installations/new";
const repo = (name: string, extra: Partial<bridge.Repo> = {}): bridge.Repo => ({
  owner: "cujoqt",
  name,
  private: false,
  defaultBranch: "main",
  pushedAt: null,
  ...extra,
});

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(bridge.listRepos).mockResolvedValue([repo("Git-Graph", { private: true }), repo("notes")]);
  vi.mocked(bridge.installUrl).mockResolvedValue(installUrl);
  vi.mocked(bridge.openGithub).mockResolvedValue();
  vi.mocked(bridge.signOut).mockResolvedValue();
});

async function show(props: Partial<Parameters<typeof Repos>[0]> = {}) {
  await act(async () => {
    render(<Repos onWatch={() => {}} onSignedOut={() => {}} {...props} />);
  });
}

test("lists repositories and filters by search", async () => {
  const onWatch = vi.fn();
  await show({ onWatch });

  expect(screen.getByRole("heading", { name: "Pick a repository" })).toBeTruthy();
  expect(screen.getByText("Private. never pushed")).toBeTruthy();
  expect(screen.getAllByRole("button", { name: /^Watch/ })).toHaveLength(2);

  fireEvent.change(screen.getByRole("searchbox", { name: "Search" }), {
    target: { value: "GRAPH" },
  });
  expect(screen.queryByText("notes")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Watch Git-Graph" }));
  expect(onWatch).toHaveBeenCalledWith(expect.objectContaining({ name: "Git-Graph" }));

  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "zzz" } });
  expect(screen.getByText("No repository matches that search.")).toBeTruthy();
});

test("no repositories links to the install page", async () => {
  vi.mocked(bridge.listRepos).mockResolvedValue([]);
  await show();

  const link = screen.getByRole("link", { name: "Add or remove repositories on GitHub" });
  expect(link.getAttribute("href")).toBe(installUrl);
  await act(async () => {
    fireEvent.click(link);
  });
  expect(bridge.openGithub).toHaveBeenCalledWith(installUrl);
});

test("a failed list can be tried again", async () => {
  vi.mocked(bridge.listRepos).mockRejectedValueOnce("offline");
  await show();

  expect(screen.getByRole("alert").textContent).toBe("Could not reach GitHub.");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  });
  expect(screen.getByText("notes")).toBeTruthy();
});

test("coming back to the window reads the list again", async () => {
  await show();
  vi.mocked(bridge.listRepos).mockResolvedValue([repo("added")]);
  await act(async () => {
    fireEvent.focus(window);
  });
  expect(screen.getByText("added")).toBeTruthy();
});

test.each([
  ["signedOut", "You were signed out. Sign in again."],
  [
    "signedOutNotRemoved",
    "You were signed out, but the saved sign-in could not be removed from this computer.",
  ],
])("%s returns to sign-in", async (failure, message) => {
  const onSignedOut = vi.fn();
  vi.mocked(bridge.listRepos).mockRejectedValue(failure);
  await show({ onSignedOut });
  expect(onSignedOut).toHaveBeenCalledWith(message);
});

const signOut = () =>
  act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Sign out" }));
  });

test.each([
  ["a list", () => vi.mocked(bridge.listRepos).mockResolvedValue([repo("notes")])],
  ["an empty list", () => vi.mocked(bridge.listRepos).mockResolvedValue([])],
  ["a failed list", () => vi.mocked(bridge.listRepos).mockRejectedValue("offline")],
  ["a list still loading", () => vi.mocked(bridge.listRepos).mockReturnValue(new Promise(() => {}))],
])("signs out from %s", async (_, given) => {
  given();
  const onSignedOut = vi.fn();
  await show({ onSignedOut });
  await signOut();
  expect(bridge.signOut).toHaveBeenCalled();
  expect(onSignedOut).toHaveBeenCalledWith(undefined);
});

test("a sign-out that leaves the saved sign-in behind says so", async () => {
  vi.mocked(bridge.signOut).mockRejectedValue("notRemoved");
  const onSignedOut = vi.fn();
  await show({ onSignedOut });
  await signOut();
  expect(onSignedOut).toHaveBeenCalledWith(
    "You were signed out, but the saved sign-in could not be removed from this computer.",
  );
});

test("a sign-out that did not happen stays here and says so", async () => {
  vi.mocked(bridge.signOut).mockRejectedValue(new Error("no answer"));
  const onSignedOut = vi.fn();
  await show({ onSignedOut });
  await signOut();
  expect(onSignedOut).not.toHaveBeenCalled();
  expect(screen.getByRole("alert").textContent).toBe("Could not sign out. Try again.");
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Sign out" }).disabled).toBe(false);
});

test("shows a notice passed in", async () => {
  await show({ notice: "Heads up." });
  expect(screen.getByRole("status").textContent).toBe("Heads up.");
});

test("says when a repository was pushed", () => {
  const now = Date.parse("2026-12-28T12:00:00Z");
  expect(pushed(null, now)).toBe("never pushed");
  expect(pushed("2026-12-28T11:59:40Z", now)).toBe("pushed just now");
  expect(pushed("2026-12-28T11:59:00Z", now)).toBe("pushed 1 minute ago");
  expect(pushed("2026-12-28T09:00:00Z", now)).toBe("pushed 3 hours ago");
  expect(pushed("2026-12-26T12:00:00Z", now)).toBe("pushed 2 days ago");
  expect(pushed("2026-09-01T12:00:00Z", now)).toBe("pushed 3 months ago");
  expect(pushed("2024-12-01T12:00:00Z", now)).toBe("pushed 2 years ago");
});
