// Mirrors the types in core/src/snapshot.rs.

export type Commit = {
  sha: string;
  title: string;
  body: string;
  author: string;
  avatarUrl: string | null;
  at: string;
  parents: string[];
  additions: number;
  deletions: number;
  changedFiles: number;
};

export type Branch = {
  name: string;
  /** Newest first. */
  commits: Commit[];
};

export type FileChange = { path: string; additions: number; deletions: number };

export type Checks = { passed: number; failed: number; total: number };

export type SentBack = { by: string; at: string };

export type PullRequest = {
  number: number;
  title: string;
  body: string;
  author: string;
  avatarUrl: string | null;
  headBranch: string;
  headOwner: string;
  fromFork: boolean;
  headSha: string;
  createdAt: string;
  commitCount: number;
  checks: Checks;
  files: FileChange[];
  sentBack: SentBack | null;
  /** Newest first. */
  commits: Commit[];
};

export type ActivityKind =
  | "push"
  | "force_push"
  | "branch_creation"
  | "branch_deletion"
  | "pr_merge"
  | "merge_queue_merge";

export type Activity = {
  id: number;
  kind: ActivityKind;
  branch: string;
  actor: string;
  avatarUrl: string | null;
  at: string;
  after: string;
};

export type Snapshot = {
  owner: string;
  name: string;
  defaultBranch: string;
  branches: Branch[];
  /** The open ones updated last. */
  pulls: PullRequest[];
  /** All the open ones, which can be more than `pulls` holds. */
  pullCount: number;
  activity: Activity[];
  /** Unix seconds. */
  fetchedAt: number;
};
