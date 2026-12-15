# Progress

Host evidence is from macOS arm64, Rust stable 1.98.1. Times are UTC.

### M0 — Workspace and upstream snapshot · 2026-12-15 12:44 · done

- Created a standalone Git repository inside this folder (the parent Desktop repository is unrelated). Added the 15-crate workspace, initial project store, branding, recipes, source pins and upstream notes. Subsequent milestone entry points are scaffolding.
- Installed just 1.59.0 and the missing rustfmt and Clippy components. Python 3.10 lacked tomllib. `python3.13 scripts/fetch-sources.py` and `python3.13 scripts/fetch-cli.py` verified six release tags, commits and SHA-256 hashes. No upstream edits.
- `cargo run --release -p craft-adapter --example inventory` first failed on AniCraft's required folder grants. With explicit read/write roots all six answered, with 17, 27, 20, 17, 34 and 5 tools in module order. All lock egui 0.37.0 and wgpu 30.0.1. See [upstream notes](docs/UPSTREAM_NOTES.md) for differences in available docs and control methods.
- `just build && just test` passed (release workspace and 16 tests, 0 ignored). `cargo clippy --workspace --all-targets -- -D warnings` and formatting passed.

### M1 — Craft adapter and contracts · 2026-12-15 12:51 · done

- Added typed intents, per-app maps, CLI catalog and sequence inspection, MCP stdio with progress/cancellation, bridges, and loopback control. Caption burn-in is resolved before delivery and applied by the export command. Sound's catalog has no equivalent of the Video ducking generator.
- A discovery call found AniCraft takes plain `commands`. Ducking needs a list of roles. The first full contract run failed on supplying both audio track arguments and an unknown Photo resize field. Fixed the translations and reran the unchanged tests.
- `cargo test -p craft-adapter -- --include-ignored` passed (8 tests, 0 ignored), as did Clippy with warnings denied. Actual headless sessions created and reopened all six project types. Checked H.264/AAC, ProRes (12 frames), layered PSD to 640×360 PNG and a 1.5 s 48 kHz WAV. Desktop-only control framing used a loopback test peer. Actual GUI input and screenshots belong to M9.

### M2 — Reproducible launch shoot · 2026-12-15 12:58 · done

- Added original vector scenes, animation, CMU SLT synthetic speech, word-timed SRTs, a 120 BPM composition, two synthetic pacing references, provenance and independent expected data. The first speech check failed because linguistic analysis alone omitted Clustergen durations. The generator now gets segment ends from the voice's trajectory model.
- `just fixtures && cargo test -p xtask fixtures` passed (2 tests, 0 ignored). Decoded stream metadata, frame counts, clipping, script coverage and a fresh two-directory SHA-256 comparison passed. A second `just fixtures` gave an empty diff across all 18 files. SHA-256 of the sorted checksum list was `865079f59f314ab2af9fe9a2b9a2fd38299decdc6045a2ffc980af06018d88db` with FFmpeg 9.0.2. Inspected sample frames. Clippy passed.

### M3 — Local media brain · 2026-12-15 13:15 · done

- Added a resumable worker pool, 720p intra proxies, signal analysis, Metal-enabled whisper-rs with checksummed model downloads, FTS5, sqlite-vec, optional local BGE embeddings, daemon socket and MCP stdio. Initial failures included missing click events, a clock classified as screen capture, and FFmpeg's filter-depth limit on a 10-minute file. Fixed with local burst tracking, straight-edge detection, and periodic samples plus a balanced cut expression.
- `cargo test -p media-brain` passed all 10 tests with none ignored. Known TTS words were exact from the synthesized timings, all planted cuts and 48 beats were exact, the shaky duplicate and clipping were flagged, line 4 alone was missing, and the clean intro ranked first. Tests also check recovery after a broken input, the 2048×1152 proxy, both local transports and all 8 MCP tools. Clippy passed with `--features semantic`. The no-default-features suite also passed before adding the long-filter and resume regression cases.
- `cargo run -p media-brain --example transcribe -- fixtures/launch-demo/intro.mp4` bypassed the SRT. With base.en, 1/10 word errors on the clean clip and 5/13 on the deliberately overloaded demo. With small.en, 2/10 and 3/13 respectively. These unconstrained recognition results do **not** meet 15% on damaged speech. M3 uses the specified exact-known-TTS criterion. No build fallback was necessary.
- `cutroom-brain --semantic` indexed all 11 sources. `cutroom-index` found the planner speech from “manage my daily schedule”. An uncached 600.1 s 1080p loop without an SRT indexed in 56.33 s on this host (1,000 words, 200 JPEGs). This synthetic measurement does not establish performance on a Mac with an M1 or on mixed real footage.

### M4 — Style Library · 2026-12-15 13:19 · done

- Added closed, version-controlled JSON Schema, metric-only local analysis (single file or folder), four starter cards, deterministic IDs, normalized weighted blending, and style-strength pacing checks. Hook, caption, SFX, B-roll and zoom categories are signal-based estimates.
- `cargo test -p style-lib` passed (4 tests, 0 ignored). Median shot lengths were 0.75 s and 3.00 s. Tests also check caption detection, energy, all weighted numeric fields, tie ordering, schema drift, malicious extra fields, and JSON-only persistence. `cargo clippy -p style-lib --all-targets -- -D warnings` passed.

### M5 — Storyboards and agent planning tools · 2026-12-15 13:26 · done

- Added five deterministic story structures, scripted and inferred lines, source trims, timed speech and graphics, shot selection, beat alignment, style pacing, and project-scoped proposal, validation and save tools with versioned prompts. Corrected the generated teaser spelling to match the starter schema.
- `cargo test -p planner` passed (5 tests, 0 ignored). Both schemas accepted all five edits at 15, 18, 21, 15 and 15 seconds. Line 4 was always flagged. Minimum distance across ten pairs was 0.536 (threshold 0.30, equal parts normalized beat edit distance and source-per-line Jaccard distance). Checked fast/slow pacing, ten unscripted versions, silent footage, subsecond briefs, caption times, reference exclusion and rejection of invalid writes. `cargo clippy -p planner --all-targets -- -D warnings` passed.

### M6 — Editable renders and media verification · 2026-12-15 13:36 · done

- Built isolated batch projects, a CPU-limited queue with progress, pause and cancellation, and a two-pass headless renderer. Sound mixes original one-shots and the score. Video generates the dialogue ducking keyframes, normalizes and burns captions. Motion renders layered, editable ProRes 4444 graphics. Photo saves the three layered PSDs and PNGs. No GUI fallback was needed.
- Initial checks exposed a borrow error, excessive caption downscaling on previews, and overlapping text on covers. Fixed these, inspected actual frames and covers, and corrected a Clippy warning. A zsh wrapper used the read-only variable `status` after the first successful verification. Reran the acceptance command directly.
- `just e2e` exited 0. `out/e2e/launch-demo-2.cutroom` has five distinct 640×360 previews then five 1920×1080 H.264/AAC masters (360, 432, 504, 360, 360 frames), three 1280×720 covers, SRT/VTT and a report. All ten timelines reopened with online sources. Every output measured −14.00 LUFS. Worst speech offset was 0.0 ms at 0.5 ms resolution. Measured style median was 1.417 s for a 1.4 s target. A deliberately shifted SRT on a scratch copy was rejected. All 21 tests across the affected crates and strict Clippy passed. M6 uses the deterministic planner directly for the mock path. M7 replaces this entry point with ACP.

### M7 — ACP sessions and scoped MCP tools · 2026-12-15 13:52 · done

- Implemented ACP v1 over stdio, opt-in draft v2 negotiation, PATH and registry discovery, a daily offline cache, checked binary installs, npm and uvx launch paths, seven scoped MCP services, single-use permissions, streaming, cancellation and file-locked project history. The CLI defaults to offline rules. Selecting a named external agent or auto is explicit.
- Found five local CLIs and 46 registry entries. Codex 0.177.4 reported no login. Claude Code reported a login. The initial Claude session returned ACP −32603 because archive extraction lost a helper's executable mode. Preserved companion modes, repaired the downloaded helper and added a regression test. The live adapter then counted all 11 clips through MCP.
- `cargo test -p acp-client -p mcp-hub` passed 11 tests (0 ignored), including seven real stdio handshakes, permission, history and invalid-path checks. The client tests also passed with `draft-v2`. Only v1 was exercised with an external agent. Strict Clippy passed after cache and test-module fixes.
- `just e2e-real-agent` passed once through the SHA-256-verified Claude Agent 0.117.1 registry distribution. Six ACP tool calls. Claude supplied five rationales and directed the local candidate generator, previews and export via MCP. Cut choices in this run came from the deterministic generator. Its prose can differ from an exact shot description. Verified the five plan writes, preview and export in history. `just e2e` passed again after requiring new action history, with 29 mock ACP tool calls including opening four real editor projects. Both batches passed all ten movie checks and the three cover checks. No credentials were copied or logged.

### M8 — Native desktop shell · 2026-12-15 14:12 · done

- Built the native egui/wgpu Studio, functional tabs and context rows, Simple/Pro and theme switches, agent discovery, streaming task panel with permissions, Stop and Pause, daemon-backed import and search, editable beats, synchronized previews and export. Added a native event and GPU screenshot harness. The first build used an obsolete raw input field. The first captures revealed an agent-panel overflow. Fixed modifier events and wrapped long messages, then checked the new captures.
- `just ui-smoke` exited 0. Under `out/ui-smoke/run-Donxyn`, 13 distinct 2600×1640 PNGs plus `smoke.json` cover both themes, all five enabled tabs, keyboard changes, a dropped fixture directory and mock ACP through export. Validated visible labels and pixel contrast. The output verifier reopened all ten timelines and passed all five masters and three editable covers. 70 indexing frames, worst UI draw 3.968 ms and worst eframe integration CPU 5.739 ms (CPU work, not display scan-out). First UI draw at 198.07 ms. Separate idle release process at 5 s showed 93,504 KiB RSS via ps.
- 21 affected-crate tests passed, no ignored tests. Formatting and strict all-target Clippy passed. At this stage the four editor panes show their launch state. Live Craft windows, signed module management and the complete review tools follow in M9–M11.
