# PLAN.md — milestones

Do these in order. Each milestone has **Build**, **Accept** (a command that must pass) and,
where it's risky, **Fallback**. Log each one in `PROGRESS.md`.

---

## M0 — Workspace and research snapshot
**Build**
- Cargo workspace with these crates (see `docs/ARCHITECTURE.md`): `shell`, `ui-kit`,
  `project`, `craft-adapter`, `craft-host`, `module-manager`, `acp-client`, `mcp-hub`,
  `media-brain`, `style-lib`, `planner`, `render-farm`, `mock-agent`, `cutroom-cli`, `xtask`.
- `justfile` with targets: `build`, `test`, `lint`, `e2e`, `e2e-real-agent`, `ui-smoke`,
  `module-e2e`, `ci-local`.
- `branding.toml` (name "Cutroom", colors, icon path), read everywhere the name appears.
- Clone the pinned upstream repos (`storytold/filmcraft`, `effectcraft`, `photocraft`,
  `soundcraft`, `vectorcraft`, `anicraft`) into `third_party/` (gitignored). Write
  `docs/UPSTREAM_NOTES.md` recording, for each: latest release tag, egui/wgpu versions,
  CLI subcommands, the MCP tool list, control-protocol methods, project file format, and
  headless render commands. **Read their `docs/agents.md` and `docs/control-protocol.md`.**
  Where this spec disagrees with upstream reality, upstream wins: update the adapter plan
  and note it.

**Accept**: `just build && just test` pass, and `docs/UPSTREAM_NOTES.md` exists with all six apps.

---

## M1 — Craft adapter and contract tests
**Build**
- `craft-adapter`: a typed client for each app over the CLI (JSON out), MCP stdio and the
  control channel. A stable intent API (list in `docs/ARCHITECTURE.md` §Intents) mapped to
  upstream command names in `craft-adapter/maps/<app>.toml`.
- Contract tests launch each app headless (`<app>-cli mcp --project …` or the CLI) and run
  every intent against a tiny generated project.

**Accept**: `cargo test -p craft-adapter -- --include-ignored` passes for FilmCraft and
EffectCraft (required) and PhotoCraft and SoundCraft (required if their headless mode exists;
otherwise record it and mark those intents `unsupported`).

---

## M2 — Fixtures
**Build**
- `xtask make-fixtures` generates `fixtures/launch-demo/` reproducibly with no internet:
  - 3 talking-head-style clips (synthetic: colored background, moving shape, TTS or tone
    speech track with known words; use FilmCraft/EffectCraft headless render, or `ffmpeg`
    if installed). Include one shaky clip, one clip with a clipped-audio section, and one
    near-duplicate.
  - 4 B-roll clips, 2 screen-recording-style clips (moving cursor and clicks), 1 logo PNG,
    1 music WAV with a clear beat.
  - `script.md` with 6 lines, one of which has no matching footage.
  - `style-ref/` with 2 short synthetic "reference" videos of different pacing (fast cuts
    vs slow).
- `fixtures/expected.toml`: ground truth for the transcript words, shot boundaries, beat
  times, bad-take flags, and the missing script line.

**Accept**: `just fixtures && cargo test -p xtask fixtures` pass, and running it twice
produces the same hashes.

---

## M3 — Media brain (indexing)
See `docs/MEDIA_BRAIN.md`.
**Build**: a daemon plus library for proxies, transcription with word timestamps (whisper via
`whisper-rs`, with the model downloaded on first run to the app data dir), shot detection,
audio beats/silence/loudness, quality flags, near-duplicate detection, bin classification,
keyframe sampling, and a SQLite index with FTS5 and vector search (`sqlite-vec`). It exposes
its own MCP server `cutroom-index`.

**Accept**: `cargo test -p media-brain` against `fixtures/expected.toml`: transcript word
error rate ≤ 15% on fixture speech (or exact if TTS-generated text is known), shot boundaries
within ±2 frames, beats within ±50 ms, all planted bad takes flagged, and the missing script
line detected.

**Fallback**: if whisper can't build on a platform, gate it behind a feature flag, use a
"transcript from sidecar SRT" path in tests, and record it.

---

## M4 — Style Library
See `docs/STYLE_LIBRARY.md`.
**Build**: `style-lib` analyzes reference videos into a `StyleCard` JSON (pacing, shot-length
distribution, hook structure, caption style guesses, zoom/punch-in rate, transitions, color
stats, music energy, SFX density). It ships 4 built-in starter cards and supports blending
cards with weights.

**Accept**: tests show the fast and slow fixture references produce clearly different cards
(median shot length differs by more than 2×), blending is linear and deterministic, and no
reference pixels or audio are stored in the card (a schema test enforces it).

---

## M5 — Planner (story → edit decision lists)
See `docs/PRODUCT.md` §Versions.
**Build**: the `planner` crate defines the `EditPlan` JSON schema (beats, clips with in/out,
captions, overlays, motion-graphic requests, music, SFX, transitions, reframes). It has:
- a deterministic **rule-based planner** (no LLM), used for tests and as a fallback,
- the **agent planner**: a prompt template plus the tools the agent uses to write `EditPlan`s,
- variant strategies: `hook_first_fast`, `story_arc`, `problem_solution_demo`,
  `teaser_15s`, `style_match`. Each must differ structurally (checked by a diversity metric
  over the beat order and the clip set).

**Accept**: `cargo test -p planner`. All 5 strategies produce valid plans on the fixtures, the
pairwise diversity is above the threshold, every script line is covered or flagged, and the
durations stay within each strategy's target.

---

## M6 — Render farm (plan → MP4 through Craft apps)
**Build**: `render-farm` turns an `EditPlan` into:
- EffectCraft `.ecproj` comps for titles, lower thirds and motion-graphic requests, rendered
  headless to ProRes or PNG sequences,
- a FilmCraft project built through the adapter (import, place, trim, captions, transitions,
  audio ducking, loudness target), exported to H.264 MP4,
- PhotoCraft thumbnails (3), using SoundCraft for music, SFX and ducking if available, or
  FilmCraft's mixer as the fallback,
- low-res preview renders first, full-res on export,
- a job queue with parallelism tuned to the CPU count, cancellation and progress events.

**Accept**: `just e2e` passes (mock agent, rule planner): 5 MP4s, 3 PNG thumbnails, an SRT
and `report.json`. `xtask verify-outputs` checks durations, resolution, audio present,
loudness within ±1 LU of target, captions aligned to within 100 ms, and that the projects
reopen in FilmCraft.

**Fallback**: if a Craft headless export path is missing, render through the GUI app driven
over `--control`. Record which path you used.

---

## M7 — ACP client and agent hub
See `docs/AGENTS_ACP.md`.
**Build**: the `acp-client` crate (ACP v1; v2 draft behind a feature flag), agent discovery
(ACP Registry `registry.json` plus a PATH scan for `codex`, `claude`, `gemini`, `opencode`),
install from the registry, and a session manager. `mcp-hub` starts and passes MCP servers
(`cutroom-index`, `cutroom-project`, `cutroom-render`, plus each Craft app's MCP) into every
session. `mock-agent` is a scripted ACP agent that runs the full pipeline through the same
tools.

**Accept**: `cargo test -p acp-client -p mcp-hub` passes. `just e2e` passes using
`mock-agent` over real ACP stdio. `just e2e-real-agent` passes, or a logged reason explains
why it can't.

---

## M8 — Shell UI (single window, persona tab bar)
See `docs/PRODUCT.md` §UI.
**Build**: an egui + wgpu window.
- **Top bar:** app mark, persona tabs (**Studio**, **Video**, **Motion**, **Photo**,
  **Sound**, plus installed extras), a `+` (module store), the agent picker and Export.
- **Studio tab:** the Drop → Brief → Versions → Review → Export flow with a Simple/Pro
  switch.
- **Context row** under the tabs changes per persona.
- An agent side panel streams the agent's messages and tool calls, with Stop.
- Dark and light themes, keyboard shortcuts (Cmd/Ctrl+1…9 switch tabs).

**Accept**: `just ui-smoke` (egui_kittest or a screenshot harness) renders each tab with
expected labels, the Studio flow completes on fixtures with the mock agent, and the frame
time stays under 16 ms while indexing runs in the background.

---

## M9 — Embedding Craft apps in tabs
See `docs/EMBEDDING.md`. Time-box tier 3 to about 6 hours of effort per OS.

**Accept**: `xtask embed-check` on this machine shows FilmCraft visible inside the Video tab
with working mouse and keyboard input, survives resizing and tab switching, and recovers
after the Craft process is killed (the tab shows "Restart"). Record the tier reached per OS
in `PROGRESS.md`.

**Fallback**: tier 1 (docked, borderless window glued to the pane) must work on all OSes.

---

## M10 — Module system
See `docs/MODULES.md`.
**Build**: a module manifest, a signed index, install, disable, enable, uninstall, reinstall,
update, rollback, per-OS/arch artifacts with SHA-256 checks, shell-API compatibility ranges,
a store UI behind `+`, and the "project needs a missing module" prompt.

**Accept**: `just module-e2e` against a local HTTP test index covers every action plus a
corrupted download (rejected), an incompatible version (refused, with a message), and a
rollback after a failed health check.

---

## M11 — Review, export and the rest of the product features
See `docs/PRODUCT.md`.
**Build**: side-by-side compare, timestamped comments turned into agent edits, mix and match
("hook from v2, ending from v4"), agent edit history with undo, the export pack (9:16, 1:1,
16:9 with subject-aware reframing; SRT; 3 thumbnails; title, description, hashtags and
chapters; platform loudness presets), brand kit, templates (built-in plus "save as template"),
series kits, the taste profile, screen-recording polish (auto-zoom on clicks, smoothed
cursor), beat-synced cuts and auto-ducking.

**Accept**: `just e2e-full` exercises comment → edit, mix and match, save-as-template → reuse,
and the export pack. All outputs pass `xtask verify-outputs`.

---

## M12 — CI, release and updater bot
See `docs/CI.md`.
**Build**: GitHub Actions workflows `ci.yml`, `release-shell.yml`, `release-module.yml` and
`upstream-watch.yml` (scheduled). Matrix: macOS arm64 and x64, Windows x64 and arm64, Linux x64
and arm64. Packaging: .dmg (signed and notarized when secrets exist), .msi (signed when secrets
exist), AppImage, .deb and Flatpak. Caching with `Swatinem/rust-cache` and sccache.

**Accept**: `actionlint` is clean. `just ci-local` runs the workflow's build and test steps
for the host platform (use `act` if available). The `upstream-watch` logic is unit-tested with
a fake GitHub releases feed: a new tag → patches apply → contract tests run → the module
index updates, or a failure issue is opened.

---

## Finish
Write the final section of `PROGRESS.md`: a status table per milestone, the embedding tier
per OS, the stubbed features, known bugs, and the next 10 tasks in priority order.
