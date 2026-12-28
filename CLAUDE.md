# Git-Graph

Design: `docs/superpowers/specs/2026-12-28-git-graph-app-design.md`.
Plans: `docs/superpowers/plans/`.

## Shipping (set by the owner, 28 December 2026)

- The first working app (phases 0 to 2 and the live demo) goes straight to `main`.
- After that, every change, however small, is its own branch and pull request,
  which Claude merges once checks pass.
- Branches are named the way a developer would: `feat/<topic>`, `fix/<topic>`,
  `chore/<topic>`.
- Commit credit: 4 of every 5 commits are authored and committed as the owner
  (identity of the initial commit), with no Claude trailers. The fifth is
  authored by Claude, with trailers. Merge commits count too.
