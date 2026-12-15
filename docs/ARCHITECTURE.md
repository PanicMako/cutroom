# Architecture

## Overview

```
┌──────────────────────── Cutroom shell (Rust, egui + wgpu) ─────────────────────────┐
│ [mark] Studio  Video  Motion  Photo  Sound  [+]          [Agent: Codex ▾] [Export] │
│ context row (changes per tab)                                                       │
│ ┌────────────────────────────── pane ──────────────────────────┐ ┌── agent panel ─┐ │
│ │ Studio flow UI  OR  an embedded Craft app surface            │ │ messages, tools│ │
│ └──────────────────────────────────────────────────────────────┘ └────────────────┘ │
└──────────────┬──────────────────────┬──────────────────────┬──────────────────────┘
               │ craft-host (spawn,    │ acp-client (stdio)    │ module-manager
               │ embed, input, health) │  + mcp-hub            │ (install/update)
   ┌───────────▼─────────┐  ┌──────────▼──────────┐  ┌─────────▼──────────┐
   │ FilmCraft process   │  │ Agent process       │  │ Module index (HTTPS)│
   │ EffectCraft process │  │ (Codex / Claude /   │  └────────────────────┘
   │ PhotoCraft process  │  │  Gemini / any ACP)  │
   │ SoundCraft process  │  └──────────┬──────────┘
   └───────────┬─────────┘             │ MCP tools
               │ CLI / MCP / --control  │
   ┌───────────▼───────────────────────▼──────────────┐
   │ media-brain daemon (index, proxies, transcripts)  │
   │ planner · render-farm · style-lib · project store │
   └───────────────────────────────────────────────────┘
```

## Why separate processes
Upstream apps pin different egui/wgpu versions. In late 2026 FilmCraft used egui 0.37 with a
patched egui-wgpu, while EffectCraft and PhotoCraft used egui 0.36 (EffectCraft with wgpu 30).
Two egui versions can't share one window, so every app runs as its own process. This also
gives crash isolation, independent updates, and memory that's freed when a tab is closed.

## Crates
| Crate | Responsibility |
|---|---|
| `shell` | The main binary. Window, top bar, panes, theming, settings, shortcuts |
| `ui-kit` | Shared egui widgets: persona pills, cards, timeline-lite, comparison player |
| `project` | The `.cutroom/` project folder model and the single source of truth (below) |
| `craft-adapter` | Stable intents → per-app commands over CLI, MCP and the control channel |
| `craft-host` | Spawns Craft processes, health checks, embedding tiers, input forwarding |
| `module-manager` | Manifests, index, download/verify/install, compatibility, rollback |
| `acp-client` | ACP client, registry discovery, agent install, sessions, permissions UI |
| `mcp-hub` | Starts our MCP servers and proxies Craft MCP servers into sessions |
| `media-brain` | Daemon: proxies, transcripts, shots, audio analysis, quality flags, index |
| `style-lib` | StyleCard extraction, blending, starter cards, the taste profile |
| `planner` | The `EditPlan` schema, rule planner, agent planner, variant strategies |
| `render-farm` | EditPlan → Craft projects → previews and exports. Job queue |
| `mock-agent` | A scripted ACP agent for tests |
| `cutroom-cli` | Headless entry point: `cutroom-cli run --in <dir> --versions 5 --out <dir>` |
| `xtask` | Fixtures, verify-outputs, ui-smoke, embed-check, module-e2e, release helpers |

## Project folder (single source of truth)
```
MyLaunch.cutroom/
  project.toml          # name, brief, brand kit ref, style cards, chosen agent
  media/                # user files (originals are never modified; symlinks or copies, user's choice)
  proxies/              # generated low-res copies
  index.sqlite          # media-brain index (FTS5 + vectors)
  plans/v1.json …       # EditPlans
  craft/film/v1.fcproj  # FilmCraft projects per version
  craft/motion/*.ecproj # EffectCraft comps
  craft/photo/*.psd|…   # thumbnails
  renders/previews/ renders/final/
  comments.json         # timestamped review comments
  history.jsonl         # every agent and user action, for undo
  assets.json           # source and license of every generated or stock asset
```
Every tab reads and writes this folder, so a thumbnail edited in Photo updates the export pack,
and a sound changed in Sound re-links into the FilmCraft timeline.

## Intents (craft-adapter, minimum set)
`project.new/open/save`, `media.import`, `timeline.insert_clip`, `timeline.trim`,
`timeline.move`, `timeline.add_transition`, `captions.import_srt`, `captions.style`,
`captions.burn_in`, `audio.set_gain`, `audio.duck_under_dialogue`,
`audio.normalize_loudness`, `color.apply_lut`, `reframe.set_aspect`, `reframe.track_subject`,
`render.frame_png`, `export.mp4`, `motion.comp_from_template`, `motion.render`,
`photo.thumbnail_from_frame`, `photo.apply_brand`, `photo.export_png`, `sound.music_bed`,
`sound.sfx_at`, `ui.screenshot`.
Each intent lists which app provides it, and whether it works headless or needs the GUI.

## Threading
The UI thread only draws. Work goes through `tokio` tasks and channels. media-brain is a
separate process talking over a local socket with JSON-RPC, and it also serves MCP.

## Performance targets
- Cold start to interactive: under 800 ms (shell only, no Craft apps).
- Tab switch to an already-running Craft app: under 100 ms.
- Index 10 minutes of 1080p footage: under 3 minutes on an M1 (proxies + transcript + shots).
- Idle shell RAM: under 150 MB.
