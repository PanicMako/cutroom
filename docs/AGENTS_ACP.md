# Agents in Cutroom

Cutroom is an [Agent Client Protocol](https://agentclientprotocol.com/) client. It ships no model. Open **Agent** or press **Cmd/Ctrl + Shift + A**. The composer is shared across workspaces in the current project.

## Choose a provider

The desktop selects the first detected ACP adapter. Before sending any text, confirm the provider in **Choose an agent**. Your choice is saved in the local profile. A project cannot select a provider or opt you into sharing. A missing or disabled adapter returns you to setup. A recognized CLI without its adapter offers **Get adapter**. With no adapter, choose **Add agent**, install one, sign in through its CLI, then select it. **Offline auto-edit (no AI)** uses built-in editing rules without a login. It cannot answer chat messages.

### Codex and Claude Code

| Agent | Install or detect | Sign in locally | Select from the CLI |
|---|---|---|---|
| Codex | Choose Codex in the registry or put `codex-acp` on PATH | `codex login` | `--agent codex` |
| Claude Code | Choose Claude in the registry or put `claude-agent-acp` on PATH. The `claude-code-acp` and `claude-acp` names also work. | `claude auth login` | `--agent claude` |

In **Menu → Help → Choose an agent**, press **Add agent**. Codex and Claude appear at the top when available. Each package says what it needs. For **Node.js + npm**, install [Node.js LTS](https://nodejs.org/en/download) with npm first. A native adapter can install directly. A package marked **uv** needs [uv](https://docs.astral.sh/uv/). For **Manual setup**, install the adapter separately and register its command in `agents/custom.json`. Search by display name or registry ID. **Hide registry** clears the search and returns to your installed providers.

Once installed, press **Check connection** beside the provider. This starts its adapter in an empty temporary folder and checks the CLI's sign-in status. It sends no project or prompt, opens no login window and leaves your selection unchanged. If the CLI is missing from PATH, Cutroom looks inside the registered adapter package. Only a companion inside that managed installation can provide the sign-in check.

When prompted, hover over **Copy command** to inspect the command and copy it. If the adapter supplied a CLI, the copied command includes its quoted path. Run it in Terminal on macOS, a terminal on Linux or PowerShell on Windows. If neither a provider CLI nor a companion was found, install the provider's CLI separately. Check again and choose **Select**. Check the connection again after updating or moving the adapter, since the copied path can change.

**Adapter connected** means that ACP negotiation succeeded and a separate login check wasn't available. **CLI signed in** confirms the CLI's local status. Only a model request exercises subscription limits and the provider's network service. An explicitly selected provider never falls back to a different provider on failure.

From a terminal, run `cutroom-cli check-agent codex` or `cutroom-cli check-agent claude` using the CLI inside the installation. On a Mac, for example, run `dist/Cutroom.app/Contents/MacOS/cutroom-cli check-agent claude` from this checkout. The command checks one installed adapter, shows its protocol and sign-in status, then opens an empty temporary session and counts the chat tools. It sends no model prompt and blocks tool calls. A successful connection can still report that sign-in is required for editing.

Only use agents you trust. Their providers can receive your messages, brief, transcripts, media names, project metadata and tool results. Cutroom sends no original footage as prompt attachments. Style references remain local and only their measurements are available. The agent CLI handles authentication. Never put credentials in launch arguments, project files or settings.

Run `cargo run -p acp-client --example discovery` to see available adapters without prompting a model. Discovery checks PATH and the local agent profile. On Unix, Finder and desktop launches also check user-local tools, Bun, OpenCode, Volta, npm, Cargo, versioned NVM folders and Homebrew on macOS. Absolute PATH entries take precedence. Only agent processes receive the extended path. No login script runs.

**Add agent** uses the [ACP Registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json). The cache in `agents/registry.json` refreshes daily when queried. The installer prefers a checksummed platform archive and supports versioned npm and uvx distributions from the registry. To register an existing adapter, put an array of objects with `id`, `name`, `command` and `args` in your local `agents/custom.json`. Keep arguments public. Managed adapters can be disabled, re-enabled or removed. External executables survive removal.

To repair an adapter, find the same release under **Add agent** and click **Install** again. Cutroom checks the new package before switching the registration. A failed download leaves the previous copy in place. A successful replacement can change the bundled CLI location. Use **Check connection** again before copying a new sign-in command.

## Ask for an edit

Open a project and type a question or edit request. **Enter** sends it and **Shift + Enter** inserts a line break. Try “Add the lower third Daylight at 0:04 in V2” or “Trim one frame from the opening picture in the open Video timeline.” Cutroom passes the selected version, playhead and workspace. The **Video playhead** label means Cutroom reads the position and selected clips from the linked timeline when you send. The latest six user and assistant messages provide follow-up context. Tool arguments and progress notes stay out of the conversation sent to the provider. **Clear chat**, changing agents and opening another project clear this context. Project history and edits remain.

Responses stream into the panel. Tool rows show progress, success or failure. **Pause** holds further work and **Stop** cancels the turn, including pending approvals. An operation already applied remains available for review. Each chat write has a separate host-side decision. A change to the underlying cut, source version or review history can invalidate a pending decision. Read the latest cut before retrying. **Allow once** applies the indicated change. **Decline** blocks further changes in that turn. Reading the pending brief or asking a question before planning leaves project settings untouched. For a new cut, the approval includes the number of versions that will be saved.

When a request stops or fails, the conversation keeps the request and partial response visible. Both stay out of later prompts. Choose **Edit request** to put the original text back into an empty message box. Review any approved changes first. To switch providers, restore the draft, choose another agent and review the text before pressing **Send**. Changing providers clears the conversation and preserves your unsent draft.

- Storyboard changes return to **Versions** for review before a new preview. Use **History** to undo a revision.
- Live document changes remain open and unsaved. Inspect them inside Cutroom and use the editor’s Save or Undo.
- Closed documents save through a temporary file after the source is checked again. The project records the previous file under `craft/history`. Existing movies stay unchanged until you republish.

## Scope and protocol

Each project task and chat turn gets a new ACP session and temporary MCP relays. Direct ACP file and terminal capabilities are disabled. Unrelated permission requests are declined. A locally installed agent is an executable with its own access to the computer. The client’s tool restrictions do not sandbox that executable.

| Service | Scope |
|---|---|
| cutroom-index | Search, summary, transcript, shots, flags, beats, keyframe metadata and script coverage |
| cutroom-project | Brief, authoring guide, plans, validation, styles, comments and version history |
| cutroom-render | Status and only the preview or export that the user requested. Chat cannot start either operation |
| video | Timeline, seek, trim, move, dissolve, color look and levels |
| motion | Add editable text to a composition |
| photo | Add a headline to a layered cover |
| sound | Change a mix track’s level |
| vector and animation | Inspect project designs |

Only available editor namespaces are passed. A fresh installation has Video and Motion. With every editor installed, a session has nine namespaces. All editor tools map to typed public adapter intents. The host owns control credentials. It connects to an open editor over the bridge and removes the tool that could replace that document. Headless tools resolve version and asset IDs inside the project. An agent cannot choose arbitrary paths. Changes to a linked document while a decision is pending invalidate the edit.

The default protocol is ACP v1. The optional `draft-v2` feature adds experimental negotiation. Only v1 has been exercised end to end.

An adapter can ask for permission even to read a storyboard. Cutroom matches the structured tool name to a service attached to this session. If Claude supplies the server's origin, it must be the matching dynamic service. Conflicting identities, requests from unrelated tools and permanent permissions are refused. A one-time tool call still passes through the project checks and approval for the proposed edit.

## Planning and verification

[System instructions](../prompts/system.md), [batch planning](../prompts/plan_versions.md), [chat](../prompts/chat.md) and [comment editing](../prompts/apply_comment.md) are versioned. Storyboard and All request agent-authored decisions. The agent reads the index and brief, chooses its shots, takes, trims, ordering, graphics and music, then calls `validate_plan`. Compact notation uses aliases and recorded take timings from `authoring_guide`. Full EditPlan JSON is also accepted. Neither validation nor alias expansion chooses the shots.

For small changes, chat also supports `validate_plan` with a `revision` object. Read the current cut using `get_plan`. Address clips, cues and beats with one-based numbers. When placing graphics, use absolute movie seconds. The host verifies that the document still matches the last read, validates the complete modified plan, then asks for approval when the agent sends `write_plan`. It preserves unedited fields exactly.

```json
{
  "revision": {
    "id": "v2",
    "changes": [
      {"op": "add_graphic", "kind": "lower_third", "text": "Deep focus", "at_s": 4, "duration_s": 0.5}
    ]
  }
}
```

Failed validation identifies the field, beat where applicable, rule and suggested correction. Successful validation returns a one-use ID scoped to that session. `write_plan` accepts it or the identical plan and checks for intervening edits. The project history records the before and after states and `detail.planning` evidence. `plan_versions` and `prepare_versions` are optional rule-based starting points. Their use is recorded separately from direct authorship.

The CLI defaults to `--agent auto`. It checks for a signed-in known CLI, then adapters without a separate login probe. Pass a specific agent ID to select one, or `--agent rules` for offline use. The desktop requests consent separately from this batch invocation.

- `just e2e` builds the test-only scripted ACP peer and CLI feature. The peer is absent from installers and the picker. CI needs no agent credentials.
- `just acp-check` initializes both local adapters and reports protocol, adapter version and CLI status without sending a prompt. `just acp-ui-check` also verifies the native picker, including consent, sign-in guidance and the visible results. These checks require both adapters.
- `just acp-setup-check` adds a fresh registry lookup and native checks for both version labels, runtime requirements, search, the empty state and reopening at 980 × 660. The search never installs a result.
- `just acp-install-check` starts with an empty user profile and no global provider commands. It needs Node.js with npm, network access and room for both temporary packages. The native picker searches for each adapter by registry ID, clicks **Install** and checks the connection. Each adapter must supply its own CLI and copyable sign-in guidance. The check verifies that installation leaves consent unchanged and removes both packages. It never executes a login command or sends a model prompt. See the [native screen comparisons](screenshots/review/acp/INDEX.md).
- `just acp-tools-check` verifies that both real adapters enumerate all nine MCP services, including the eight editing actions. It opens a temporary session with no prompt and a blank project. The relays block all tool calls during this check. Install the six editor CLIs first.
- `just acp-registry-check` downloads the current Codex and Claude adapters into a temporary profile. It checks discovery, disable, re-enable and removal with the packaged two-editor CLI. Each adapter must report its registry version, ACP v1 and 41 tools on five services. The check needs network access and npm. It sends no model prompt. Codex can require sign-in to open the tool session even after a successful ACP handshake. The default path is the local Mac build. On another platform, pass the installed `cutroom-cli` executable as the argument.
- `just acp-transport-check` runs the actual installed Codex and Claude adapters against [local, synthetic streaming responses](../scripts/check_acp_transport.py). Add `--registry` to download fresh adapters in a temporary profile. Requires the default adapter launch commands, FFmpeg and the sample project tools. Each adapter must read the project, validate a revision, use the returned validation ID, obtain one approval and save the exact 4.00–4.50 s title. The check uses isolated homes, sends no request to a live model and cannot verify a subscription. Its local fixture is excluded from the installed app.
- `just acp-transport-check --native` exercises the same local provider simulation through a [native window](screenshots/review/acp/INDEX.md). It opens the synthetic project, chooses the adapter, types into the composer and verifies that the adapter received the typed request. It checks the approval text, pending save, six successful tools, reply and exact saved edit. This requires the Video and Motion desktop builds and an active display. Add `--registry` for a clean installation. Set `CUTROOM_REVIEW_LIGHT=1` to exercise the light theme.
- `just e2e-real-agent` uses a signed-in external adapter on the synthetic shoot and may incur provider charges. It checks the rendered files, all five direct writes and the structural distance of each saved edit from the corresponding offline plan.
- `just chat-check` checks the timed title above through the scripted peer. `just real-chat-check` exercises the same change through a signed-in provider. Both operate only on a fresh synthetic fixture.
- To test a specific provider, use `just real-chat-check codex` and `just e2e-real-agent codex`, or `just real-chat-check claude` and `just e2e-real-agent claude`. These send the synthetic project text to the chosen provider and can use paid capacity.
- To keep both providers' reports for comparison, use separate output folders. Run `just e2e-real-agent codex out/codex` and `just e2e-real-agent claude out/claude`. Each command verifies the movies, covers and direct plan writes in its own folder. The default folder remains `out/e2e-real`.
- `just agent-test`, `just ui-smoke` and `just embed-check` exercise permissions, native document edits, the composer, approvals, cancellation, undo and the live bridge.
