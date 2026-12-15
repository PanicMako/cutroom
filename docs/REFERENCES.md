# References (checked December 2026; re-verify against the live sources at M0)

## ArtCraft Crafting Apps
- Site: https://getartcraft.com
- GitHub org: https://github.com/storytold
- FilmCraft: https://github.com/storytold/filmcraft (see docs/agents.md, docs/control-protocol.md, docs/project-files.md)
  - `filmcraft-cli commands` (650+), `filmcraft-cli mcp` (stdio; `--bridge 127.0.0.1:9876` to a running app started with `--control 9876`; `--project p.fcproj` headless)
  - MCP tools: command_list, command_run, project_inspect, sequence_inspect, media_import, render_frame; bridge adds ui_inspect, ui_elements, ui_click, ui_drag, ui_key, ui_type, ui_screenshot, ui_control
  - No FFmpeg inside. Exports H.264 MP4, ProRes, DNxHR, MJPEG, MXF, PNG seq, GIF, WAV. Captions SRT/WebVTT/SCC with burn-in. BS.1770/R128 loudness
- EffectCraft: https://github.com/storytold/effectcraft (`.ecproj` versioned JSON; `effectcraft-cli mcp`; `effectcraft-cli render --comp Main --out main.mp4`; `--control 9877`)
- PhotoCraft: https://github.com/storytold/photocraft
- Launcher (update model reference): https://github.com/storytold/craft-launcher
- License: MIT OR Apache-2.0. ArtCraft name, logos and marks are excluded and must be removed in forks

## Agent Client Protocol
- Spec and registry: https://agentclientprotocol.com (registry JSON: https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
- Codex adapter: https://github.com/zed-industries/codex-acp (package `@agentclientprotocol/codex-acp`)
- Claude adapter: https://github.com/agentclientprotocol/claude-agent-acp
- Rust: the `agent-client-protocol` crate (check crates.io for the current name and version)

## Codex goals
- https://developers.openai.com/codex/use-cases/follow-goals
- https://developers.openai.com/cookbook/examples/codex/using_goals_in_codex

## GitHub Actions runners
- https://docs.github.com/en/actions/reference/runners/github-hosted-runners

## Competitors (for UX reference only)
- invideo Editor (agentic editor), OpusClip AI Producer, Eddie AI, Descript, CapCut, Screen Studio (screen-recording polish)
