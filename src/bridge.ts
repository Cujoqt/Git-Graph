// Every call the screens make out of the web view. No answer carries a token.
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";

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
/** The GitHub page that chooses which repositories the app can see. */
export const installUrl = () => invoke<string>("install_url");
/** Opens a github.com address in the browser; the app allows no other. */
export const openGithub = (url: string) => openUrl(url);
