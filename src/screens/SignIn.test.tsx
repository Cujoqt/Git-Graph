import { act, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import * as bridge from "../bridge";
import SignIn from "./SignIn";

vi.mock("../bridge");

const prompt = { userCode: "WDJB-MJHT", verificationUri: "https://github.com/login/device" };
const writeText = vi.fn(async (_text: string) => {});

/** A promise the test settles by hand. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (why: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(navigator, { clipboard: { writeText } });
  vi.mocked(bridge.signInStart).mockResolvedValue(prompt);
  vi.mocked(bridge.signInWait).mockReturnValue(new Promise(() => {}));
  vi.mocked(bridge.signInCancel).mockResolvedValue();
  vi.mocked(bridge.openGithub).mockResolvedValue();
});

async function click(name: string) {
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name }));
  });
}

test("shows the code and opens GitHub", async () => {
  render(<SignIn onSignedIn={() => {}} />);
  await click("Sign in with GitHub");

  expect(screen.getByText("WDJB-MJHT")).toBeTruthy();
  expect(screen.getByText("Enter this code on github.com:")).toBeTruthy();
  expect(screen.getByText("Waiting for GitHub. The code works for 15 minutes.")).toBeTruthy();
  await click("Copy code and open GitHub");
  expect(writeText).toHaveBeenCalledWith("WDJB-MJHT");
  expect(bridge.openGithub).toHaveBeenCalledWith(prompt.verificationUri);
});

test("says where to go when GitHub cannot be opened", async () => {
  writeText.mockRejectedValueOnce(new Error("denied"));
  vi.mocked(bridge.openGithub).mockRejectedValue("no browser");
  render(<SignIn onSignedIn={() => {}} />);
  await click("Sign in with GitHub");
  await click("Copy code and open GitHub");

  expect(screen.getByRole("alert").textContent).toContain(prompt.verificationUri);
  expect(screen.getByText("WDJB-MJHT")).toBeTruthy();
});

test("expired code offers a new one", async () => {
  vi.mocked(bridge.signInWait).mockRejectedValueOnce("expired");
  render(<SignIn onSignedIn={() => {}} />);
  await click("Sign in with GitHub");

  expect(screen.getByRole("alert").textContent).toBe("That code expired.");
  expect(screen.queryByText("WDJB-MJHT")).toBeNull();
  await click("Get a new code");
  expect(screen.getByText("WDJB-MJHT")).toBeTruthy();
  expect(bridge.signInStart).toHaveBeenCalledTimes(2);
});

test("a failed start can be tried again", async () => {
  vi.mocked(bridge.signInStart).mockRejectedValueOnce("offline");
  render(<SignIn onSignedIn={() => {}} />);
  await click("Sign in with GitHub");

  expect(screen.getByRole("alert").textContent).toBe("Could not reach GitHub.");
  await click("Sign in with GitHub");
  expect(screen.getByText("WDJB-MJHT")).toBeTruthy();
});

test("moves on once GitHub accepts the code", async () => {
  const onSignedIn = vi.fn();
  vi.mocked(bridge.signInWait).mockResolvedValue();
  render(<SignIn onSignedIn={onSignedIn} />);
  await click("Sign in with GitHub");

  expect(onSignedIn).toHaveBeenCalledWith(undefined);
});

test("moves on with a warning when the sign-in could not be saved", async () => {
  const onSignedIn = vi.fn();
  vi.mocked(bridge.signInWait).mockRejectedValue("notSaved");
  render(<SignIn onSignedIn={onSignedIn} />);
  await click("Sign in with GitHub");

  expect(onSignedIn).toHaveBeenCalledWith(
    "Your sign-in could not be saved on this computer, so you will have to sign in again next time.",
  );
});

test("leaving the screen cancels the wait and ignores its answer", async () => {
  const wait = deferred<void>();
  const onSignedIn = vi.fn();
  vi.mocked(bridge.signInWait).mockReturnValue(wait.promise);
  const view = render(
    <StrictMode>
      <SignIn onSignedIn={onSignedIn} />
    </StrictMode>,
  );
  await click("Sign in with GitHub");
  vi.mocked(bridge.signInCancel).mockClear();

  view.unmount();
  await act(async () => wait.resolve());

  expect(bridge.signInCancel).toHaveBeenCalled();
  expect(onSignedIn).not.toHaveBeenCalled();
});

test("shows why the user was sent back here", () => {
  render(<SignIn onSignedIn={() => {}} message="You were signed out." />);
  expect(screen.getByRole("alert").textContent).toBe("You were signed out.");
});
