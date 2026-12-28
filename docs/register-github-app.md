# Register the GitHub App

Git-Graph signs in through a GitHub App. The project's own app is already set
up, so you only need this if you run a fork under your own name.

## Create it

On github.com, open Settings, then Developer settings, then **New GitHub App**.

| Field | Value |
|---|---|
| GitHub App name | Any free name. It gives the app its URL name (the slug) |
| Homepage URL | Your repository's address |
| Callback URL | Leave empty |
| Expire user authorization tokens | **On** (also listed as "User-to-server token expiration" under Optional features) |
| Enable Device Flow | **On** |
| Webhook, Active | **Off** |
| Where can this GitHub App be installed? | **Any account** |

Repository permissions:

| Permission | Access |
|---|---|
| Metadata | Read-only |
| Contents | Read and write |
| Pull requests | Read and write |
| Checks | Read-only |
| Commit statuses | Read-only |

Do not generate a client secret or a private key. The app uses neither.

Both switches in bold matter: without device flow no sign-in code can be
issued, and without expiring tokens GitHub sends no refresh token, so sign-in
fails.

## Build with it

Two values are needed, both public:

- the **Client ID** shown on the app's settings page;
- the **slug**, the last part of `https://github.com/apps/<slug>`.

Set them when building:

```sh
GITGRAPH_CLIENT_ID=<client id> GITGRAPH_APP_SLUG=<slug> npm run tauri build
```

Without them the build uses the project's app.

## Try a CI build

Each CI run attaches `git-graph-windows` and `git-graph-macos` to its summary
page. Neither is signed by a registered developer:

- Windows: SmartScreen may warn. Choose "More info", then "Run anyway".
- macOS: unzip, then run `xattr -dr com.apple.quarantine Git-Graph.app` before
  opening it.
