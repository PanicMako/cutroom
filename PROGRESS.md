# Progress

Host evidence is from macOS arm64, Rust stable 1.98.1. Times are UTC.

### M0 — Workspace and upstream snapshot · 2026-12-15 12:44 · done

- Created a standalone Git repository inside this folder (the parent Desktop repository is unrelated). Added the 15-crate workspace, initial project store, branding, recipes, source pins and upstream notes. Subsequent milestone entry points are scaffolding.
- Installed just 1.59.0 and the missing rustfmt and Clippy components. Python 3.10 lacked tomllib. `python3.13 scripts/fetch-sources.py` and `python3.13 scripts/fetch-cli.py` verified six release tags, commits and SHA-256 hashes. No upstream edits.
- `cargo run --release -p craft-adapter --example inventory` first failed on AniCraft's required folder grants. With explicit read/write roots all six answered, with 17, 27, 20, 17, 34 and 5 tools in module order. All lock egui 0.37.0 and wgpu 30.0.1. See [upstream notes](docs/UPSTREAM_NOTES.md) for differences in available docs and control methods.
- `just build && just test` passed (release workspace and 16 tests, 0 ignored). `cargo clippy --workspace --all-targets -- -D warnings` and formatting passed.
