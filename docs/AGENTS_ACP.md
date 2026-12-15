# Agents: ACP client, discovery and tools

Cutroom ships no model. It is an **Agent Client Protocol (ACP) client** and uses whatever
agent the user already has.

## Discovery
1. **PATH scan** on launch for known CLIs: `codex`, `claude`, `gemini`, `opencode`, `qwen`,
   and any others listed in config.
2. **ACP Registry**: fetch `https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json`
   (cache it, refresh daily). Show the entries in "Add agent".
3. Adapters for agents without native ACP: Codex through `@agentclientprotocol/codex-acp`
   (or the registry's distribution), and Claude Code through
   `@agentclientprotocol/claude-agent-acp`. Resolve the exact package names from the registry
   at runtime. Don't hardcode them if the registry provides them.
4. Auth stays with the agent's own CLI login. Cutroom never handles or stores tokens.

## Session
- One ACP session per project task, with the working directory set to the project folder.
- Cutroom passes MCP servers into the session:
  - `cutroom-index`: search media, get the transcript, shots, flags, beats, keyframes (as image
    paths for vision-capable agents).
  - `cutroom-project`: read and write the brief, plans, comments and history; get the brand kit
    and style cards.
  - `cutroom-render`: render a preview or export, render a frame, get a job's status.
  - The Craft MCP servers (`filmcraft-cli mcp --bridge …` when the app is open, headless
    otherwise), and the same for EffectCraft, PhotoCraft and SoundCraft. They're exposed under
    prefixed names (`video.*`, `motion.*`, …) by `mcp-hub`.
- Permissions: read-only tools are auto-allowed. Writes inside the project are allowed with
  history. Deleting user media or anything outside the project needs explicit approval in the
  agent panel.

## Prompts (stored in `prompts/`, versioned)
- `system.md`: role, the tool usage policy, "plan in EditPlan JSON, then build", never use
  reference footage in edits, keep originals untouched.
- `plan_versions.md`: given the brief, index summary, style cards and strategy list, return N
  EditPlans that differ structurally, each with a one-line rationale.
- `apply_comment.md`: given a comment with a timestamp plus the current plan, return a minimal
  plan diff.
- `hooks.md`, `script_from_footage.md`, `missing_shot_graphic.md`.

## mock-agent
A deterministic ACP agent (Rust) that answers the prompts above by calling the rule-based
planner and the same MCP tools. It's used by `just e2e` and in CI.
