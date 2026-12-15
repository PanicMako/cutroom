# Cutroom spec pack for Codex

1. Unzip into an empty folder and `git init`.
2. Install: Rust stable, `just`, `actionlint`, and optionally `ffmpeg` (used for test fixtures only) and `act`.
3. Log in to Codex, then run `codex features enable goals`.
4. Open Codex in this folder, enable full-auto mode, and paste the line from `GOAL.txt`.
5. Check progress any time with `/goal` and read `PROGRESS.md`.

Files:
- `PROMPT.md`: what to build and when it's finished
- `AGENTS.md`: hard rules (Codex reads this automatically)
- `PLAN.md`: milestones M0 to M12, each with an acceptance check
- `docs/`: architecture, product/UX, embedding, modules, agents (ACP), media brain, style library, CI, risks, references
- `PROGRESS.md`: Codex's log
- `templates/`: starter manifest, EditPlan schema and justfile

"Cutroom" is a placeholder name. Change it in `branding.toml` once Codex creates it.
