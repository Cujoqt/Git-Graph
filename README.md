# Git-Graph

A desktop app for Windows and Mac that shows a GitHub repository's branches,
commits and pull requests on one live dot-matrix graph.

[![The live graph, with new commits dropping in](docs/media/live-graph.gif)](https://cujoqt.github.io/Git-Graph/)

[Try the live demo](https://cujoqt.github.io/Git-Graph/). It runs the app's
screens in your browser on sample data.

It is in early development. **There are no installers yet.** Each
[CI run](https://github.com/Cujoqt/Git-Graph/actions/workflows/ci.yml) keeps a
Windows `.exe` and a zipped Mac app as downloadable artifacts (you must be
signed in to GitHub). They are not signed by a registered developer, so Windows
and macOS will warn you before opening them.

## What works today

- Sign in with GitHub using a short code; the sign-in is kept in the system
  keychain.
- Pick one of the repositories you allowed the app to see.
- A live graph, checked every 10 seconds: a lane for the default branch and for
  up to six others, open pull requests with their check results, who is working
  now, and an activity feed with details on hover.
- "Review" opens the pull request on GitHub.
- Sign out.

If GitHub refuses the repository's activity list, the feed is built from commits
instead, and branches without a pull request do not appear.

## Coming

- Review, merge and send back pull requests in the app.
- More animation.
- Desktop alerts, older history and settings.
- Installers on GitHub Releases.

The [design and roadmap](docs/superpowers/specs/2026-12-28-git-graph-app-design.md)
has the detail.

## Building

You need Node 22, a stable Rust toolchain and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/).

```sh
npm ci
npm run tauri dev               # run the app
npm run tauri build             # build it
npm test                        # screen and model tests
cargo test -p gitgraph-core     # core tests, no desktop libraries needed
```

The web demo needs only Node:

```sh
npm run build:demo              # static site in dist-demo/
npx vite preview --mode demo    # serve it at /Git-Graph/
node scripts/record-demo.mjs    # record the GIF again
```

Recording also needs `ffmpeg` and Playwright's Chromium
(`npx playwright install chromium`).

## Licence

[MIT](LICENSE)
