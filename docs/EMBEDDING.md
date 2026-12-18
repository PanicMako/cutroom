# Windowless editors

Cutroom owns the native application window. Each enabled editor is a separate process with its own egui, wgpu, project, undo history and preferences. It draws **inside the host framebuffer**. Moving, clipping, hiding or minimizing the host always affects the same composited pixels. There is no editor window to reorder. This is tier 3 on the three backends below. See [the redesign log](../PROGRESS.md#single-window-redesign) for actual native test coverage.

## Build and check

```sh
just sources
just patch-check
just desktop
just editor-probes
just single-window-check
just embed-check
```

Install the [pinned CLI dependencies](UPSTREAM_NOTES.md) as well. The desktop builder accepts a list such as `just desktop video motion`. It checks HEAD and the tag against the exact SHA, applies the selected patches in a disposable Git archive, copies [cutroom-pane](../crates/pane/) as a path dependency and builds with the original dependency versions under `--locked`. Neither the developer checkout nor a user's installed standalone editor is modified. The fingerprint covers the pin, all selected patch bytes and the helper. The editor compiles the helper against *its own* upstream egui and eframe patch table. The dependency versions stay isolated by process.

### When an editor changes its dependency graph

Vector shares one [entry point patch](../patches/vectorcraft/embed.patch) between releases. Its 0.26.0 lockfile already contains a dependency that 0.25.3 needs to add. The [patch bases](../patches/locks.toml) record which release commits were used to prepare the two lockfile diffs. Only [the module pins](../modules/index.toml) select the actual releases.

For these editors the builder picks one lockfile diff, using the most recent reviewed base at or below the pinned version. An exact base must match its recorded commit. `just patch-check` runs `git apply --check` on the combined selection and enforces one 300-line budget per editor including dependency changes. A mismatch or a failed `cargo build --locked` stops the build. No alternative patch is tried and no lockfile is regenerated in CI.

If a new candidate needs a different diff, prepare it against the exact candidate commit in a disposable archive. Check that the diff only adds the pane and its required dependencies or features. Add `patches/<app>/lock-vX.Y.Z.patch` and the corresponding tag and SHA in the patch bases file. Recheck the shipping pin as well as the candidate. A change to the built editor at an existing pin requires a new bundle revision. The [weekly gates](CI.md#weekly-editor-channel) still apply.

`CUTROOM_EMBED` identifies a loopback port. When it is absent the editor uses the original eframe entry point and file services. When present, the guest requires the surface ABI, a random per-launch challenge and a live parent connection. The host rejects pre-redesign binaries before launching them. Failed imports, incompatible versions and crashes lead to recovery in the same pane. **No floating window fallback** is permitted. There is no tier 2 fallback implemented for devices that lack compatible GPU sharing.

## Rendering and ownership

The editor runs its original app creator, input hook, logic, UI, wgpu callbacks, screenshot callbacks and exit handler. The integration uses the public, documentation-hidden `CreationContext::_new_kittest` and `Frame::_new_kittest` constructors in eframe 0.37. The helper supplies a real offscreen device, queue, render state, physical dimensions, scale and egui context. The constructors do not provide a winit window or eframe storage. Changes to this interface need another build and a native test before a pin can be promoted. The guest does not run a second desktop event loop. Calls that require a native editor window, such as moving the window from its title bar, have no separate window to act on.

The host worker sends a numbered turn containing bounds and input. The guest paints RGBA8 when dirty and completes its GPU submission before returning a numbered picture. A new resource handle is required on initial allocation or resize. The host imports on the same backend, copies to its own reusable sampling texture and completes the transfer before the next turn gives the guest write access. Per-turn completion provides ordering on both queues. The UI thread never waits for that handshake. It registers the latest local texture in the eframe renderer and paints with a pane clip rect. Old bindings are unregistered when replaced. Normal frame transport performs no CPU pixel readback. Explicit screenshots and the integrity tests request readbacks.

| Backend | Exchange and cleanup |
|---|---|
| macOS Metal | A private IOSurface backs an RGBA Metal texture. The guest sends a Mach send right to a random bootstrap service. The receiver checks the kernel audit trailer against the supervised PID, validates the descriptor and releases the received right. The two processes retain the surface while needed. Destroying the receive right retires the bootstrap service. The editor uses accessory activation policy. |
| Windows D3D12 | A committed shareable texture has an unnamed NT handle. The host duplicates the handle from the supervised process, opens and validates the resource, and closes the duplicate. Both queues hand ownership back in COMMON state. The guest retains its original handle for the allocation lifetime. |
| Linux Vulkan | Two Vulkan image transfers use a tightly packed device allocation, avoiding incompatible image tilings. Prefer `VK_EXT_external_memory_dma_buf`. A driver with only opaque external file descriptors can use `VK_KHR_external_memory_fd`. A Unix socket passes the descriptor through SCM_RIGHTS. Check peer PID, device and driver UUIDs, dimensions and memory type. Queue-family release and acquire barriers bracket the transfer. Successful imports take ownership of the descriptor. This path uses neither global desktop coordinates nor XWayland. |

Both devices must support the chosen exchange on the same GPU. A missing feature, unsupported driver, wrong sender, stale picture or oversize allocation fails closed. There is no pixel streaming over the control connection. The shared-surface channel never sends an editor command. All application intents go through [craft-adapter](../crates/craft-adapter/) and the CLI, MCP bridge or authenticated public control endpoint.

Vulkan submits two command buffers together. The first uses wgpu to initialize the attachment and transition the image. The second records the native transfer and ownership barriers. wgpu 30 rejects mixing both encoding APIs on a single encoder. The queue submission must stay atomic because the shell can sample an existing texture on the same queue.

## Input, sheets and focus

- Mouse, captured drags, precision scrolling, zoom, rotation, touch, modifiers, keyboard, IME composition, clipboard and file drops are routed against the last presented pane. Keep the shell's persona and settings shortcuts. While a host popup, file sheet or modal owns input, it takes priority over the guest. Route cursor shapes, copy and paste requests, and IME rectangles back to the host.
- Convert pane-local points to editor coordinates at the current display scale, including guest zoom and the fit factor for narrow panes. Surface allocation stays at the exact physical pixel dimensions. Forward the same scale to the editor on resize. Leave each upstream toolbar, icon, widget and document renderer unchanged.
- egui viewports are embedded in the root. Photo and Vector use the upstream in-pane file chooser. Other file requests travel over a separate authenticated connection so a synchronous picker cannot block the host renderer. On macOS and Windows create the native picker with the Cutroom frame as parent. On Linux use the in-window browser to prevent an unowned helper launching if a desktop portal is missing. `CUTROOM_PANE_PICKER=1` also selects that browser elsewhere. Directory reads and save-path checks run on workers. Never let a hidden guest put a picker over the active workspace.

## Documents, health and recovery

Enabled editors warm in Studio. An untitled workspace has a private profile before a project exists. Hidden editors keep the latest texture and service the control channel at low frequency. `--on-demand` starts in quick tools and only loads professional editors when requested. It is also used for the lightweight regression checks. Project and document identities determine recovery profiles.

Switching personas preserves open documents. Replacing a document, changing a module, opening a project or quitting checks the affected documents first. A worker reads the public saved state for Video, Motion, Sound and every Vector document. Photo and Animation require the application's own close decision. A cancellable close event also protects against a newly dirty project or a modal. The macOS embed hook keeps the editor's close decision and omits standalone AppKit termination. A refusal returns to the editor. For an unsaved project, **Save or discard…** opens the editor's own decision, including its Cancel option. After finishing the editor dialog, retry the original action. A missing response never implies consent to discard. Revert is a separate, confirmed action for a linked timeline.

After 15 minutes of inactivity the host can release a document if the public API confirms all work is saved. Active jobs and modal interactions suspend this timer. A return invalidates an outstanding idle check. A newly linked render can replace a clean hidden editor through the same probe and close decision. A dirty, unknown, busy or deferred document stays put. Photo and Animation stay warm until an actual document transition, since neither exposes complete idle status. Change memory behavior under Performance or with `CUTROOM_IDLE_MINUTES`. Zero keeps editors warm. A process exit, lost surface or three missed health checks offers Restart. Active file requests suspend the health timeout. Video's journal can restore an unsaved timeline and the supervisor restores its active sequence. Other recovery depends on the editor's own journal support.

Live preview sends the selected storyboard to a clean blank Video project through the bridge while other versions render headlessly. The encoder reads the saved timeline. A generated preview, export or changed cut is linked to its own project document. An editor with other unsaved work always has priority over a new selection.

## Acceptance evidence

- `cargo test --locked -p cutroom-pane --lib -- --nocapture` includes two independent processes and devices. It compares a distinct RGBA pattern on every frame across three odd widths, rejects replay and missing resize handles, and checks the retained host textures after the guest exits. On Linux the test prints the chosen external-memory type. Use `VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation` with the validation layers installed for additional diagnostics. A Mesa software adapter can advertise the DMA-BUF extension while only offering opaque descriptors to the current process.
- `just editor-probes` generates temporary documents, exercises all six MCP bridges, checks hide, show, resize and actual texture pixels, and tests the guest close handler. Animation's control endpoint has no screenshot operation, so inspect its imported texture directly.
- `cargo xtask single-window-check` launches a real native shell with private data. A separate observer enumerates CGWindowList and NSRunningApplication on macOS, EnumWindows and native window styles on Windows, or X11 EWMH client lists or a Wayland compositor tree on Linux. X11 needs an EWMH manager such as Openbox. Native Wayland enumeration requires Sway or Hyprland. Unsupported compositors fail the check. The renderer itself does not depend on those inspection tools.
- Each checkpoint requires a stable host window, six distinct editor processes and zero editor windows or Dock/taskbar entries. The harness exercises project reopening, all personas, a pointer tool selection followed by a keyboard change, resize, crash and recovery. The Mac test also opens and cancels Video's file sheet and checks its AppKit parent. Switch time runs from the incoming shortcut to GPU screenshot completion. This does not measure display scanout.
- `just embed-check` additionally exercises an approved Live build, public Video inspection, minimize and restore, unsaved recovery after a forced crash, project and quit guards, cancelling the editor’s own Save prompt, confirmed revert, authoritative saved state and timed clean retirement. Evidence stays under `out/single-window-check/`, `out/embed-check/` and `out/dock-probes/`. On macOS the diagnostic shell runs behind normal windows, never joins other Spaces and keeps the title-bar controls usable. The observer also rejects a raised diagnostic window. Captures request background paint from eframe. Regular use has normal window ordering.
