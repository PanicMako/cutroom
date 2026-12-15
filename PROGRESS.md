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
