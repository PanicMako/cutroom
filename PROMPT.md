# PROMPT.md — the goal

You are building **Cutroom** (working codename, rename later in one place: `branding.toml`).

Cutroom is a single-window, native Rust, AI-first video studio. The user drops in raw footage
(plus an optional script and style references) and an AI agent of the user's choice
(Codex, Claude Code, Gemini CLI or any other ACP agent) organizes it, plans a story, edits
several distinct versions, generates motion graphics, captions, sound and thumbnails, and
exports. Every step stays editable by hand inside real professional tools: the open-source
ArtCraft "Crafting Apps" (FilmCraft, EffectCraft, PhotoCraft, SoundCraft, VectorCraft,
AniCraft), each running as its own process and shown inside Cutroom's window behind an
Affinity-style tab bar at the top.

## Read these first, in this order

1. `AGENTS.md` — hard rules. They override everything else.
2. `PLAN.md` — milestones, each with an acceptance check you must run and pass.
3. `docs/ARCHITECTURE.md`
4. `docs/PRODUCT.md`
5. The other files in `docs/` as each milestone needs them.

## The goal

Work through `PLAN.md` milestone by milestone, M0 to M12, in order. A milestone is done only
when its acceptance command passes on this machine and you have logged the evidence in
`PROGRESS.md`. Don't skip ahead. Don't mark anything done on reasoning alone.

The goal is complete when **all** of these are true:

1. `cargo build --release --workspace` and `cargo test --workspace` pass.
2. `just e2e` passes. It runs the headless end-to-end pipeline on `fixtures/launch-demo/`
   with the mock agent and writes 5 distinct MP4 versions, 3 thumbnails, an SRT and a
   `report.json`, all validated by `xtask verify-outputs`.
3. `just e2e-real-agent` passes once with a real ACP agent found on this machine (Codex
   preferred). If no real agent can be authenticated, log why in `PROGRESS.md` and continue.
4. The desktop app launches. `xtask ui-smoke` screenshots every top-bar tab and
   checks that each one rendered (non-blank, expected labels present).
5. Embedding works per `docs/EMBEDDING.md`: the tier you reached is recorded, and tier 1
   (docked-window fallback) works at minimum.
6. Modules install, disable, enable, uninstall, reinstall, update and roll back against the
   local test module index (`xtask module-e2e`).
7. `.github/workflows/` builds for macOS arm64 and x64, Windows x64 and arm64, and Linux x64
   and arm64. `actionlint` passes, and the workflow logic is tested locally where possible.
8. `PROGRESS.md` has an honest final section: what works, what's stubbed, known bugs, and the
   next 10 tasks.

## How to work

- Keep a short running log in `PROGRESS.md`: one entry per milestone with the commands you
  ran and their results.
- When stuck for more than about 45 minutes of effort on one sub-problem, take the documented
  fallback, record it, and move on. Every risky milestone has one.
- Commit after each milestone, with the message `M<n>: <summary>`.
- Prefer small, tested crates over clever ones. Each crate has unit tests.
- Never weaken a test to make it pass. Fix the code or record the failure honestly.
