# AGENTS.md — hard rules for any agent working in this repo

These rules override every other document.

## Upstream ArtCraft apps
1. **Never change their UI or features.** Craft apps are dependencies, not our code.
2. The only allowed changes to upstream code are the small "embed mode" patches in
   `patches/<app>/*.patch`, described in `docs/EMBEDDING.md`. Each patch must:
   - be under ~300 changed lines,
   - be inert unless the `CUTROOM_EMBED` env var is set,
   - apply cleanly with `git apply` against the pinned upstream tag,
   - be written so it can be proposed upstream as a pull request.
3. Upstream versions are pinned in `modules/index.toml` (tag + commit SHA). Updating means
   bumping the pin, re-applying patches, and passing the module contract tests. No floating
   `main`.
4. **Trademarks:** the ArtCraft name, logo and "A" mark are not under the MIT/Apache license.
   Never use them in our name, icons, splash screens or store listings. Refer to the apps by
   function in the UI (Video, Motion, Photo, Sound). The About screen credits them as
   "Built on open-source FilmCraft, EffectCraft, … (MIT/Apache-2.0)". Keep their LICENSE and
   ATTRIBUTION files in each module bundle.

## Talking to the Craft apps
5. Drive the apps **only** through their public surfaces: the `<app>-cli` CLI, `<app>-cli mcp`
   (stdio MCP, headless or `--bridge`), and the `--control <port>` JSON-lines channel. No
   scraping, no private memory access.
6. All calls to Craft commands go through our adapter crate `craft-adapter`. It maps our
   stable intents (e.g. `timeline.insert_clip`) to each app's current command names. When
   upstream renames a command, only the adapter changes. The contract tests in
   `craft-adapter/tests/` must cover every intent we use.

## Architecture
7. The shell is native Rust (egui + wgpu). **No Electron, no web view, no Tauri** for the main UI.
8. Each Craft app runs as a **separate process**. Never link two egui versions into one binary.
9. Heavy work (indexing, transcription, rendering) never runs on the UI thread. The shell
   stays at 60 fps while the media brain indexes.
10. Local-first. Footage never leaves the machine unless the user explicitly picks a cloud
    model in settings.

## Agents
11. Cutroom is an **ACP client**. It does not ship its own LLM. Agents are found through the ACP
    Registry and by scanning PATH. All agent tool access goes through MCP servers that
    Cutroom passes to the session.
12. Tests use `mock-agent` (a scripted ACP agent in this repo), so CI never needs credentials.
13. Never store API keys or tokens in the repo, logs or test fixtures. Auth belongs to the
    agent CLI.

## Content and legal
14. **No downloading from YouTube or other platforms.** Style references come from files the
    user drops in, or links the user fetches themselves. The Style Library stores derived
    *style metrics* only, never reference footage, frames, audio or graphics, and never
    places reference content in an edit.
15. Voice cloning only for the user's own voice, behind an explicit consent checkbox.
16. Generated or stock assets record their source and license in the project's `assets.json`.

## Code quality
17. Rust stable, edition 2024. `cargo clippy -- -D warnings` and `cargo fmt --check` are clean.
18. Every crate has unit tests. Every milestone has an acceptance command in `justfile`.
19. Errors shown to users say what happened and what to do. Never show raw error text.
20. Don't weaken, skip or delete tests to get green. Record real failures in `PROGRESS.md`.
