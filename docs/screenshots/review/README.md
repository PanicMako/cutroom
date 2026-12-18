# Reviewing the desktop interface

Use the [screen index](INDEX.md) to compare the same state in both color modes.
The right column includes the relevant [source excerpts](../../DESIGN.md#primary-references).
Start with [first launch](pairs/first-first-run.webp), [both docks open](pairs/studio-split-docks.webp),
[footage](pairs/studio-footage.webp), [the storyboard](pairs/studio-versions.webp),
[review](pairs/studio-review.webp), [the Video timeline](pairs/tools-quick-video.webp),
[Live editing](pairs/session-host.webp) and [delivery](pairs/studio-export.webp).
The [agent comparisons](acp/INDEX.md) cover installed adapters, clean installations and a complete chat edit with each adapter using local responses.

## What changed during review

| Comparison | Finding and correction |
|---|---|
| [Stopped request](pairs/studio-chat-stopped.webp) and [restored draft](pairs/studio-chat-edit-request.webp) | Stopping left the text in the transcript where it could reach another session. **Edit request** restores it to an empty message box. The panel shows a warning if an edit was approved. Sending takes a separate action. |
| [Vector workspace](pairs/editors-vector.webp) | A standalone desktop update offer covered the canvas. Every embedded process now receives its own version selection from Cutroom. The workspace opens directly at the chosen version. |
| [Claude approval](acp/pairs/claude-chat-approval.webp) and [Codex result](acp/pairs/codex-chat-edited.webp) | A long adapter warning pushed the request out of view, and a time unit wrapped onto its own line. Show a concise warning in the conversation, keep it out of follow-up prompts and put timing on the next line of the approval. |
| [Agent picker at 980 pt](acp/pairs/connections-registry-compact.webp) | The registry scrollbar touched Install and the dialog moved as results changed. Reserved a gutter and a stable number of whole rows. Display the runtime alongside each package and keep login instructions with the relevant provider. |
| Unified switcher and the Video toolbar | Separate tinted pills competed with the document. Grouped the tools and add control in one well. One solid segment marks the workspace. A highlighted tab and an underline indicate the current version. Short names stay visible even at 980 pt. |
| Publisher panels and the Photo inspector | Repeated rounded containers added a second edge around panels. Aligned dock tabs, content and resize handles. Moved spacing inside each pane and used a single divider. Dock width follows the workspace and the accent marks the active tab. |
| First launch and import | The drop target advanced the parent cursor and collided with the sample at minimum width. Kept the overlay within its own bounds, fitted the contact strip to the available space and grouped import and destination choices. Source rows now put duration in one column and warnings alongside filenames. |
| Brief, versions and review | Kept the five steps in a 36 pt row. Aligned labels and value fields. At small widths the selected storyboard moves above its scene list. The shared viewer clock and selected version remain visible when entering Video. |
| Desktop controls and quick tools | Matched 12 pt control type and compact 24–28 pt heights. Rasterized one line-icon family for the monitor, rail and inspector. Aligned scene boundaries, track labels and the playhead. Preserved the dark monitor surround in both color modes. |
| Export and settings | Put the framing guide beside cut information and grouped deliverables by version. Labelled the guide as a source thumbnail. Split the shortcut list across two columns so Done remains accessible. |
| Native editor chrome | The two Cutroom rows and the edge of the GPU pane remain fixed when changing personas. Each editor's own palette and interface remain intact. Light mode can therefore surround a dark editor. |
| [Editor inventory](pairs/studio-manage.webp) and [compact layout](pairs/studio-compact-manage.webp) | The version headings drifted away from their rows and the last status line ran into the footer. Anchored each column and tightened vertical spacing on smaller screens. The native checks now measure all six rows at 980 and 1300 pt. |
| [Signed download](pairs/store-progress.webp) and [cancellation](pairs/store-cancelled.webp) | Kept the editor name, transferred bytes, total size and Stop download above the rows. Stopping leaves the current installation usable. A missing offer disables Install. Built-in versions show their local availability. |
| [Update](pairs/store-updated.webp), [rollback](pairs/store-rolled-back.webp) and [deletion](pairs/store-delete-sound.webp) | Show the previous version alongside Roll back and include rollback files in the space estimate. The confirmation names the editor and explains what stays. A [removed editor](pairs/store-removed.webp) offers [reinstall](pairs/store-reinstalled.webp) on the same row. |

## Evidence and reproduction

Run `just design-check` with the six patched desktops, pinned CLIs, FFmpeg, a working
desktop and Python 3 with Pillow. The check starts real windows with disposable
profiles. On the Mac these diagnostics stay behind ordinary windows. It captures
the rendered window content through the GPU, including the composited editor.
The OS frame, other applications and desktop are outside the capture. Separate
OS checks verify the visible window count, application entries and sheet parent.

The signed store run serves two integration revisions of the same native Sound
binary over loopback. It transfers a real archive, interrupts a transfer,
updates and rolls back the editor, then removes and reinstalls it. The check
compares the project bytes before and after. The [app update offer](pairs/store-release-offer.webp)
uses illustrative signed metadata. The installer URL in that test is never contacted.
Separate updater tests exercise actual replacement and recovery.

The optional `python3 scripts/review-ui.py --agents` pass needs both installed adapters,
Node.js with npm and network access. It runs the [two native picker checks](../../AGENTS_ACP.md#planning-and-verification)
in each color mode and writes a separate [manifest](acp/captures.json).
Use `python3 scripts/review-ui.py --agents --existing out/redesign/acp-runs.json`
to recheck the same captures without fetching new packages.

The main run list lives in `out/redesign/native-runs.json`. Rebuild the comparisons
from those exact runs with `python3 scripts/review-ui.py --existing out/redesign/native-runs.json`.
The [capture manifest](captures.json) records the original PNG paths relative to
`out/`, display scales, SHA-256 digests and any regions excluded from the review
copy. Some tests deliberately toggle the theme. Columns follow the actual
captured setting, including after a relaunch.

The comparison images are reduced for review. The Motion product mark and
Video's session status strip, which can show the tester's home directory, are
masked in these copies. The originals used for verification remain unchanged.
The reference excerpts are for comparison only and are excluded from builds.
Mock sessions in the test captures exercise the ACP protocol without sending
the fixture to an external agent. Timing samples measure the drawing and
integration work during indexing. They do not establish physical display
latency, and the captures do not verify other operating systems.
