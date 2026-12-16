# Architecture

## Overview

```
┌──────────────────────── Cutroom shell (Rust, egui + wgpu) ─────────────────────────┐
│ [mark] Studio  Video  Motion  Photo  Sound  [+]          [Agent: Codex ▾] [Export] │
│ context row (changes per tab)                                                       │
│ ┌────────────────────────────── pane ──────────────────────────┐ ┌── agent panel ─┐ │
│ │ Studio, quick tools or a composited editor surface           │ │ messages, tools│ │
│ └──────────────────────────────────────────────────────────────┘ └────────────────┘ │
└──────────────┬──────────────────────┬──────────────────────┬──────────────────────┘
               │ craft-host (spawn,    │ acp-client (stdio)    │ module-manager
               │ embed, input, health) │  + mcp-hub            │ (install/update)
   ┌───────────▼─────────┐  ┌──────────▼──────────┐  ┌─────────▼──────────┐
   │ FilmCraft process   │  │ Agent process       │  │ Module index (HTTPS)│
   │ EffectCraft process │  │ (Codex / Claude /   │  └────────────────────┘
   │ PhotoCraft process  │  │  Gemini / any ACP)  │
   │ SoundCraft process  │  └──────────┬──────────┘
   │ VectorCraft process │             │ MCP tools
   │ AniCraft process    │             │
   └───────────┬─────────┘             │
               │ CLI / MCP / --control  │
   ┌───────────▼───────────────────────▼──────────────┐
   │ media-brain daemon (index, proxies, transcripts)  │
   │ planner · render-farm · style-lib · project store │
   └───────────────────────────────────────────────────┘
```

## Why separate processes
The shell owns the toolbar, guided flow, player, timeline, drawing surfaces and
inspectors. Ordinary edits go through an edit plan or a scoped design document.
The preview and delivery workers use the pinned tools headlessly. Enabled
workspaces warm in the background. The shell composites each editor's
offscreen texture and sends input to the visible pane. An optional
`--on-demand` mode waits for an explicit editor request. See [Embedding](EMBEDDING.md).

The [current pins](UPSTREAM_NOTES.md) all report egui 0.37 and wgpu 30.
They have individual lockfiles, patches and release schedules. Process
isolation contains crashes and lets users update or remove an editor
independently. No editor is linked into the Rust shell. The windowless
helper compiles separately in the shell and each pinned desktop build.

## Crates
| Crate | Responsibility |
|---|---|
| `shell` | The main binary. Window, composited editor pane, per-workspace dock layouts, document tabs, menus and shortcuts |
| `ui-kit` | Dark and light tokens, five accents, licensed icon atlas, segmented switcher, workflow and control states |
| `project` | The `.cutroom/` project folder model and the single source of truth (below) |
| `craft-adapter` | Stable intents → per-app commands over CLI, MCP and the control channel |
| `craft-host` | Supervises editors, health checks, file sheets, input and frame exchange |
| `cutroom-pane` | Windowless eframe backend, IOSurface, D3D12 and Vulkan GPU exchange |
| `module-manager` | Signed catalogs, editor activation and rollback, app downloads and a private updater executable |
| `acp-client` | ACP discovery, registry installs, handshake, CLI status, scoped sessions and permission responses |
| `mcp-hub` | Per-task MCP relays, validation and approval, project edits and typed editor operations through craft-adapter |
| `media-brain` | Daemon: proxies, transcripts, shots, audio analysis, quality flags, index |
| `style-lib` | StyleCard extraction, blending, starter cards, the taste profile |
| `planner` | The `EditPlan` schema, rule planner, agent planner, variant strategies |
| `render-farm` | EditPlan → Craft projects → previews and exports. Job queue |
| `mock-agent` | A scripted ACP agent for tests |
| `cutroom-cli` | Headless entry point: `cutroom-cli run --in <dir> --versions 5 --out <dir>` |
| `xtask` | Fixtures, verify-outputs, ui-smoke, single-window-check, embed-check, module-e2e, release helpers |

## Project folder (single source of truth)
```
MyLaunch.cutroom/
  project.toml          # name, brief summary, chosen agent
  brief.json            # detailed planning, style, brand and delivery choices
  media/                # imported copies, originals stay untouched
  proxies/              # generated low-res copies
  index.sqlite          # media-brain index (FTS5 + vectors)
  plans/v1.json …       # EditPlans
  craft/film/v1.fcproj  # FilmCraft projects per version
  craft/motion/*.ecproj # EffectCraft comps
  craft/photo/*.psd     # layered covers with Photo installed
  craft/sound/          # sessions, linked media and mixes
  craft/vector/         # layered designs, native artwork, PNG and SVG
  craft/animation/      # scenes, keyframes, posters and movies
  renders/previews/ renders/final/
  comments.json         # timestamped review comments
  history.jsonl         # every agent and user action, for undo
  assets.json           # source and license of every generated or stock asset
```
Every tool uses this project. The user saves a full-editor document, then
publishes its linked media explicitly. [Rendering](RENDERING.md) explains the
distinction between changes to the plan, a preview and a delivered master.
Appearance, layout, editor profiles, modules and agent registrations live in
application data. They stay local when a project is shared.

## Intents (craft-adapter, minimum set)
`project.new/open/save`, `media.import`, `timeline.insert_clip`, `timeline.trim`,
`timeline.move`, `timeline.add_transition`, `captions.import_srt`, `captions.style`,
`captions.burn_in`, `audio.set_gain`, `audio.duck_under_dialogue`,
`audio.normalize_loudness`, `color.apply_lut`, `reframe.set_aspect`, `reframe.track_subject`,
`render.frame_png`, `export.mp4`, `motion.comp_from_template`, `motion.render`,
`photo.thumbnail_from_frame`, `photo.apply_brand`, `photo.export_png`, `sound.music_bed`,
`sound.sfx_at`, `ui.screenshot`.
Each intent lists which app provides it, and whether it works headless or needs the GUI.

## Chat and planning

The local profile records the user's agent choice. Project metadata records who
made an edit. The ACP client creates a new session per task with a set of named
stdio services. Each service relays calls to Cutroom over a private local socket.
The host owns the project root, permission decisions and editor credentials.
The adapter CLI handles authentication. See [agent setup and verification](AGENTS_ACP.md).

The agent reads the index and brief before saving a plan. Validation accepts
full plans, explicit shot lists and targeted revisions. The returned identifier
binds the proposed cut and previous state to one session. A write consumes that
identifier and checks for intervening edits. History records the author, source
of the decisions and the before and after states. The host requests user approval
for each chat write. A read-only chat question leaves pending settings untouched.

## Release and installation boundaries

An installed app owns its private binaries and read-only resources. Video and
Motion ship in the signed payload. Optional editor archives come from a signed
HTTPS catalog, an embedded offline catalog or a separately selected local
folder. The compiled key determines trust. A changed URL or folder never
selects a new publisher. A per-key revision counter prevents replay.

Desktop and CLI sessions hold shared leases. The installer needs an exclusive
lease and a clean document decision. A worker verifies the staged archive,
switches the active version, probes the public adapter and saves an activation
record. It keeps one previous working editor. Removal records a tombstone so
an absent editor cannot silently fall back to a local developer binary.

For app upgrades, the private updater checks the parent process and repeats
the signed offer and package checks. It signals readiness over a pipe. The
shell requests a clean shutdown only after the user asks to restart. Closing
the pipe without a commit vetoes installation. After parent exit, macOS and
AppImage installations use atomic exchange. Windows Installer uses signed MSI
packages. A headless health check validates the installed version, resources
and executables before the previous copy can be retired. See [updates](MODULES.md)
and the [release process](CI.md#weekly-editor-channel).

## Threading
The UI thread draws and submits requests. Worker threads and Tokio tasks
communicate through channels. The indexing daemon serves local JSON-RPC
and the same library backs the index MCP server. Audio uses a bounded ring
buffer. The video decoder drops stale frames after a seek or version change.
Editor supervision and installation run outside the draw loop.

## Performance targets
- Cold start to interactive: under 800 ms (shell only, no Craft apps).
- Tab switch to an already-running Craft app: under 100 ms.
- Index 10 minutes of 1080p footage: under 3 minutes on an M1 (proxies + transcript + shots).
- Idle shell RAM: under 150 MB.
