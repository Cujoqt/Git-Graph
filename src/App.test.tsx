import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import App from "./App";
import * as bridge from "./bridge";

vi.mock("./bridge");

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(bridge.signInCancel).mockResolvedValue();
  vi.mocked(bridge.installUrl).mockResolvedValue("https://github.com/apps/x/installations/new");
  vi.mocked(bridge.listRepos).mockResolvedValue([
    { owner: "cujoqt", name: "Git-Graph", private: false, defaultBranch: "main", pushedAt: null },
  ]);
});

async function show() {
  await act(async () => {
    render(<App />);
  });
}

test("asks a signed-out user to sign in", async () => {
  vi.mocked(bridge.signedIn).mockResolvedValue(false);
  await show();
  expect(screen.getByRole("heading", { name: "Git-Graph" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Sign in with GitHub" })).toBeTruthy();
});

test("takes a signed-in user to the picker and on to a repository", async () => {
  vi.mocked(bridge.signedIn).mockResolvedValue(true);
  await show();

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Watch Git-Graph" }));
  });
  expect(screen.getByRole("heading", { name: "cujoqt/Git-Graph" })).toBeTruthy();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Pick another repository" }));
  });
  expect(screen.getByRole("heading", { name: "Pick a repository" })).toBeTruthy();
});
