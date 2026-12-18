# Cutroom review handoff

Review the current checkout against the original [product brief](../PROMPT.md), the [milestones](../PLAN.md) and the later single-window specification in the local `REDESIGN.md`. Apply the [repository rules](../AGENTS.md) first. Report each finding with its severity, file and line, reproduction steps and the smallest corrective change. Distinguish a reproducible failure from a missing native test. Start with the [current status and evidence](../PROGRESS.md#final-status).

## What changed

| Work | Scope | Where to check |
|---|---|---|
| M0–M5 | Pinned editor interfaces, synthetic shoot, local indexing, metrics-only reference styles, five structurally different plans | [Upstream inventory](UPSTREAM_NOTES.md), [index](MEDIA_BRAIN.md), [styles](STYLE_LIBRARY.md), [planner](../crates/planner/src/) |
| M6–M12 | Editable source documents, previews, loudness and caption checks, ACP, native UI, modules, review, export packs and installer workflows | [Rendering](RENDERING.md), [milestone results](../PROGRESS.md#acceptance-by-milestone) |
| Redesign 1–3 | Affinity research and licensed icons, one GPU-composited window, grouped personas, guided Studio, two color modes, accent selection and workspace layouts | [Design](DESIGN.md), [window ownership](EMBEDDING.md), [211 comparisons](screenshots/review/INDEX.md) |
| Redesign 4 | Chat, streaming, cancellation, one-time approvals, agent-authored plans and scoped editor operations. The scripted peer is confined to tests. | [Agent guide](AGENTS_ACP.md), [ACP client](../crates/acp-client/src/), [MCP services](../crates/mcp-hub/src/) |
| Redesign 5 | Signed editor lifecycle, optional separate local catalog, app update helper, six-target weekly release matrix, pin review and failure reports | [Modules](MODULES.md), [CI setup](CI.md), [weekly workflow](../.github/workflows/upstream-watch.yml) |

The original audit found separate floating editors, five pastel finishes, agent-directed rule plans and a packaged scripted peer. The redesign supersedes those choices. On Apple silicon, verify that Cmd+M minimizes the entire app and that an editor never owns a second window or Dock entry. The diagnostic shell must stay behind ordinary Mac applications. The editor processes themselves are intentional.

## Evidence in this checkout

| Inspect | What it establishes |
|---|---|
| `dist/Cutroom.app` and the adjacent `dist/Cutroom Editors` folder | The standalone Apple silicon app includes Video and Motion. The signed folder supplies the other four workspaces. The larger installer ending in `-offline.dmg` carries that same catalog. Both are ad hoc signed. |
| [Video](screenshots/video.png), [Versions](screenshots/versions.png), [Review](screenshots/review.png) and [Appearance](screenshots/appearance.png) | Unedited production captures. The disposable test agent was removed before opening the saved project. Codex is selected pending consent. |
| `out/installed-check/run-AVO60E/window` and `out/redesign/r4-ship-verified-1.log` | Review the ten sets of OS observations, the 980 pt version selector and the restored editor after a forced crash. The sibling project contains 20 renders made with an external test peer. |
| `out/e2e-real/launch-demo-5.cutroom/history.jsonl` and `out/redesign/authored-real4.log` | Five Codex-authored plans and the measured difference from the offline planner. Check `detail.planning` on the writes. The timed chat test is in `out/redesign/codex-chat1.log`. |
| `out/e2e-real-claude/launch-demo.cutroom/history.jsonl`, `out/redesign/r6-claude-e2e1.log` and `r6-claude-chat1.log` | A live Claude session authored five distinct cuts. A separate live revision added one lower third from 4.00 to 4.50 seconds. Compare the before and after plans in `out/chat-check/run-qaDzmt/launch-demo.cutroom`. |
| `out/redesign/r6-finder-check2.log` and `r6-codex-audit1.log` | Both real adapters negotiated ACP v1, listed tools and reported a signed-in CLI. Codex's prior five deliveries verified again. A fresh request hit a provider limit. |
| [16 agent picker comparisons](screenshots/review/acp/INDEX.md), `out/redesign/acp-setup-compact1.log` and `acp-install-native2.log` through `acp-install-native3.log` | Tested both color modes and a 980 pt window. A separate disposable profile searched for and installed Codex 2.16.1 and Claude Agent 0.118.1, connected with each adapter and showed the bundled CLI sign-in actions. No provider was confirmed or prompted. |
| [Codex chat](screenshots/review/acp/pairs/codex-chat-approval.webp), [Claude chat](screenshots/review/acp/pairs/claude-chat-edited.webp) and `out/redesign/r5-native-chat4.log` through `r5-native-chat5.log` | Eight additional comparisons cover selection, draft, approval and result. Both real adapters received the composer text and saved one exact timed revision. Their model responses were simulated locally. Inspect the six tool results in each native capture report and the single approved write in project history. |
| `out/redesign/r4-acp-gate1.log` and `out/redesign/acp-transport-registry-r4a.log` | Installed and freshly downloaded adapters read the cut, validated the change, requested one edit approval and wrote a lower third from 4.00 to 4.50 seconds. The provider responses came from a local fixture. |
| `out/redesign/r4-matching-tools1.log` and `out/redesign/r4-batch-replay6.log` | Both adapters also replayed five existing plans through the packaged CLI. Each completed 17 tool calls, ten movie checks and three layered covers. This proves transport and rendering with simulated replies. Only the earlier live Codex session proves original model choices. |
| `out/redesign/weekly-matrix1.log` and `out/redesign/dmg-rollback-final1.log` | Six native editor builds and temporary signed installs on this host, plus upgrade and rollback with the actual small DMG. The other five runner environments and public publication remain unverified. |

## Checks that matter most

1. Run `just single-window-check` and `just embed-check` on a native desktop with the six pinned builds. Inspect the OS samples, resize, real tool selection, file-sheet owner, dirty-document guard and Video journal recovery. Try another display and a Space transition.
2. Run `just acp-check` and `just acp-tools-check` with both adapters. Use `just acp-registry-check` to check fresh installations against the packaged client. Run `just acp-transport-check --registry` for a local edit through each adapter. Inspect the planning evidence in the saved project history. Confirm that a stale approval or canceled turn cannot write. Both Codex and Claude completed a live timed edit and five directly authored cuts. The [real checks](AGENTS_ACP.md#planning-and-verification) use provider capacity.
3. Run `just ci-local`, `just e2e-full`, `just module-e2e`, `just store-check`, `just updater-check` and `just watch-test`. Use the [package checks](CI.md#standalone-builds) on a freshly built pair. Confirm the editor folder matches the compiled publisher, the installed CLI refuses the scripted agent, and updates preserve the prior version on failure.
4. Review the weekly job's branch permissions, candidate reconstruction, 36-archive validation, signature checks and order of publication. This checkout has no Git remote. Hosted workflows, platform signing, notarization and the public channel still need a real publisher. Keep claims for Windows, Intel Mac and Linux separate from Apple silicon evidence.

Builds and run logs are local. The older Linux ARM64 packages predate this redesign. Do not use those packages to judge the current renderer. The visual comparisons include scripted test sessions. The shipping app uses a local agent choice and requires explicit consent before sending project text.
