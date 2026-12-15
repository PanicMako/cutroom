# Embedding Craft apps inside the Cutroom window

Goal: each Craft app appears inside a Cutroom tab pane as if it were part of Cutroom, with no
separate window chrome, full frame rate, and working input.

Upstream apps are native egui + wgpu. There's no web view, so iframes are out. Each app is a
separate process (see ARCHITECTURE.md). Pick the highest tier that works per OS and record it.

## Tier 3 (target): shared GPU surface plus input forwarding
- The Craft app, when started with `CUTROOM_EMBED=<socket path>`, renders its egui output into
  an offscreen texture that's shared with the shell:
  - macOS: an `IOSurface`-backed `MTLTexture`. Send the IOSurface ID (or mach port) over the socket.
  - Windows: a D3D12 shared NT handle (`CreateSharedHandle`). Duplicate it into the shell process.
  - Linux: a dmabuf fd (Vulkan `VK_EXT_external_memory_dma_buf`), sent with `SCM_RIGHTS`.
- The shell imports the texture into its own wgpu device (via the `wgpu-hal` interop for each
  backend) and draws it as the pane's content.
- Input: the shell sends raw pointer, keyboard, IME, scroll and modifier events over the socket.
  The patch injects them into the app's egui `RawInput` each frame.
- Resize: the shell sends the pane size and scale factor. The app reallocates the shared texture.
- Frame pacing: the app signals frame-ready on the socket (or with a shared fence) and the shell
  repaints. Show the latest frame. Never block the shell's UI thread.
- Clipboard, cursor shape, file drag-and-drop and native dialogs are proxied through the socket. File
  dialogs open in the shell.
- The patch lives in `patches/<app>/embed.patch` and should mostly touch the eframe/winit startup
  (swap the window surface for the offscreen target). Keep it small and generic, and write it
  so it can be upstreamed as an `--embed` feature.

## Tier 2: native child window
- Windows: `SetParent` the app's HWND into the pane HWND as `WS_CHILD`, borderless.
- Linux X11: `XReparentWindow`. Wayland: not possible this way, so use tier 1 or 3.
- macOS: a cross-process child NSWindow isn't supported, so skip.
- Needs a tiny patch, or an env var, for borderless startup and the parent handle.

## Tier 1 (required fallback): docked borderless window
- Start the app borderless (patch: `with_decorations(false)` when `CUTROOM_EMBED_DOCK=1`).
- The shell keeps the app window glued to the pane rectangle: it follows moves, resizes, minimize, Space
  or desktop changes, and z-order. It hides the window when its tab isn't active.
- macOS: set the window level and collection behavior to move with the shell. Use the
  Accessibility API only if the user grants it. Otherwise position it through the patch over the socket.

## Health
- craft-host pings each app's control channel every 2 s. If 3 pings are missed, the pane shows
  "Video stopped responding → Restart", and the project autosave is reloaded.
- Craft apps start lazily on first tab open and stay warm. Apps idle for more than 15 minutes
  can be suspended (configurable).

## embed-check (xtask)
Launches the shell plus FilmCraft and verifies: the pane is non-blank and shows a known
FilmCraft widget (via `ui_inspect`); a synthetic click on a known widget takes effect (via
control-channel state); resizing works; switching tabs and back keeps the state; and killing
the process shows Restart and restart recovers.

## Running the dock implementation

Run `just sources`, provision the pinned CLIs, then run `just patch-check` and
`just desktop video`. With no argument `just desktop` builds all six. Set
`CUTROOM_PYTHON` to a Python 3.11+ executable if needed. The script checks both
the tag and HEAD against the pin. It extracts that exact commit into the ignored
build directory, applies only the corresponding embed patch, builds with the
upstream lockfile and publishes the executable next to its CLI. Source checkouts
remain untouched. `cargo xtask embed-check` needs the generated fixtures and
the Video desktop. It builds a missing Video desktop from the local pinned
checkout. `just embed-check` generates the fixtures too.

This implementation uses tier 1. The host provides a loopback listener port in
`CUTROOM_EMBED`, sets `CUTROOM_EMBED_DOCK=1` and gives the new process a
single-use random challenge. With either switch absent the app uses its own
normal window settings. The private connection carries only physical bounds,
visibility, level, focus and tab shortcuts. It never executes editor commands.
The window reports its actual post-placement state and corrects unexpected
moves at the next update. Mouse, keyboard, IME and native dialogs use the
editor's normal input stack. On macOS the borderless window follows the
active Space and can join a full-screen Space. Desktop focus changes lower
the window level. No Accessibility or screen recording permission is needed.
On Linux, run an X11 session or enable XWayland. Native Wayland compositors
do not expose global window placement.

Supervisors check the public control endpoint every two seconds. A process
exit, a dead window connection or three consecutive missed checks offer a
restart. FilmCraft journals are isolated per project or document. Recovery
also reopens the active sequence recorded by the supervisor. Hidden tabs stay
warm for 15 minutes. Set `CUTROOM_IDLE_MINUTES` to change that interval or
use zero to keep them warm until the project closes. Save work in the editor
before changing documents. Recovery of unsaved work depends on each editor's
own journal support.

In Pro mode, turn on **Live**, return to Studio and approve a new storyboard.
A blank Video tab builds the selected preview through the bridge while the
other versions render headless. The builder checks for a clean empty document.
The encoder reads the saved timeline in a separate process. Existing documents
are never replaced by the agent's open tool. Agent-facing editor services on
warm tabs use scoped, task-lifetime local sockets. The shell keeps the control
credential and launches the matching CLI bridge.

The acceptance harness records independent GPU readbacks of the shell and
editor in a new folder under `out/embed-check`, plus actual window geometry,
minimize, input, bridge and recovery results in `smoke.json`. For a separate geometry
probe run `cargo run -p craft-host --example inspect -- 0`, replacing 0 with
1 through 5 for Motion, Photo, Sound, Vector and Animation. Animation's public
control surface only acknowledges the connection, so its check uses window
bounds and visibility without an image readback.
Use `just editor-probes` to run all six in sequence. Each one also checks
the live MCP bridge against its private sample document.
