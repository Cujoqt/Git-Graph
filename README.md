# Git-Graph

A desktop app for Windows and Mac that shows a GitHub repository's branches,
commits and pull requests on one live dot-matrix graph.

It is in early development: there is nothing to install yet.

- [Design and roadmap](docs/superpowers/specs/2026-12-28-git-graph-app-design.md)

## Developing

You need Node 22, a stable Rust toolchain and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/).

```sh
npm ci
npm run tauri dev               # run the app
npm test                        # screen and model tests
cargo test -p gitgraph-core     # core tests, no desktop libraries needed
```

## Licence

[MIT](LICENSE)
