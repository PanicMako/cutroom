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
    otherwise), with separate namespaces for Video, Motion, Photo, Sound, Vector
    and Animation. Only available, enabled tools are passed to the agent.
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

## Running the client

Build the workspace first so the chosen client can find its sibling `cutroom-mcp`
and `mock-agent` executables. The shell and CLI launch a new ACP process for each task.
The CLI defaults to the offline rule planner. Pass `--agent mock` for the offline ACP peer,
`--agent auto` to select a real detected agent, or a specific CLI ID. Auto selection
prefers a signed-in Codex CLI, then a signed-in Claude CLI, then a detected adapter
without a separate login probe. External agents are an explicit choice. Their providers
can receive text returned by the tools. No source media is attached to the prompt.

Run `cargo run -p acp-client --example discovery` to check availability without a prompt.
The platform's application data directory contains `agents/registry.json`, which can
be used offline and is refreshed daily. The signed-in CLI remains responsible for
authentication. The adapter installer prefers a checksummed platform package. It also
supports versioned registry npm distributions and uvx launch commands. Executables
on PATH or in the application data folder's `agents/custom.json` can be used directly.
The latter accepts an array of `id`, `name`, `command`, `args` objects. Only provide
public launch options. Keep credentials in the agent's own login system.

On packaged Unix builds launched from Finder or a desktop menu, discovery also
checks user-local tools, Bun, OpenCode, Volta, npm, Cargo and versioned NVM
directories, plus Homebrew on macOS. The normal absolute PATH entries take
precedence. Only the agent processes get this extra search path. The shell
does not source a login script.

The full installation passes nine stdio server specifications to a session.
The three core services are always present. A fresh two-editor package adds
`video` and `motion`. Enabling all extras adds `photo`, `sound`, `vector` and
`animation`. Each is an invocation
of the hub restricted to one tool namespace and the canonical project directory.
The editor servers proxy a subset of the adapter intents, with version IDs in place
of arbitrary local paths. They expose no raw command dispatcher. Direct ACP file and
terminal capabilities are disabled. Permission requests outside the scoped operations
default to rejection in batch mode. The desktop can approve a request once. These
restrictions govern requests through the client. An independently installed agent
is a local executable and requires the same trust as running that CLI directly.

The default protocol version is 1. The optional `draft-v2` feature adds experimental
version negotiation. Only v1 has been exercised end to end. The scriptable acceptance
workflow checks the history written by the MCP servers as well as the artifacts.
The real agent authors the rationales, directs the planning and render calls, and uses
the same validated deterministic candidate generator as the offline planner. More
detailed edits use `get_plan`, `validate_plan` and `write_plan`.

When an editable document is already open, its stdio server forwards requests
over a temporary local socket to the shell. The shell starts the upstream MCP
bridge on demand and suppresses the tool that replaces an open document.
Control credentials stay out of agent arguments and environment lists.
The render server also uses this connection in the desktop so Stop and Pause
control the active render queue. The selected preview in Live mode is assembled
through the connected Video editor after approval.
