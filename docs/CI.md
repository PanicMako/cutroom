# CI, releases and the upstream watcher (GitHub Actions)

## Matrix
| Target | Runner label |
|---|---|
| macOS arm64 | `macos-26` (or `macos-latest`) |
| macOS x64 | `macos-26-intel` |
| Windows x64 | `windows-latest` |
| Windows arm64 | `windows-11-arm` |
| Linux x64 | `ubuntu-24.04` |
| Linux arm64 | `ubuntu-24.04-arm` |

Check the labels against GitHub's current runner docs at build time. Keep them in one
`matrix.json` so they're easy to change.

## Workflows
- `ci.yml` (on push and PR): fmt, clippy, unit tests, `just e2e` (Linux x64 plus macOS arm64),
  `actionlint`.
- `release-shell.yml` (tag `shell-v*`): build the shell per target, package (.dmg, .msi,
  AppImage, .deb, Flatpak manifest), sign if the secrets are present, upload to GitHub
  Releases, and update `index.json`.
- `release-module.yml` (workflow_dispatch or call with `module`, `upstream_tag`): check out the
  upstream repo at the tag, apply `patches/<module>/`, build per target, run the module
  contract tests, package, sign and upload, then update and re-sign `index.json`.
- `upstream-watch.yml` (scheduled daily): for each module, compare the latest upstream release
  to the pinned one. If it's newer, run `release-module` with it. If it fails, open an issue
  with the logs and keep the old pin.

## Signing (all optional; skip cleanly when the secrets are missing)
- macOS: Developer ID Application cert plus notarization (`APPLE_*` secrets).
- Windows: Azure Trusted Signing or a code-signing cert (`WINDOWS_*` secrets).
- The module index: a minisign private key (`INDEX_SIGNING_KEY`).

## Speed
`Swatinem/rust-cache`, sccache, building only the changed modules, and running the matrix in
parallel. Use public repos to get free standard runners. Private macOS minutes are the
expensive ones.

## Local
`just ci-local` runs the same steps for the host platform. Use `act` for Linux jobs if it's
installed.
