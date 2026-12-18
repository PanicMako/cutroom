# Cutroom

[![Native CI](https://github.com/PanicMako/cutroom/actions/workflows/ci.yml/badge.svg)](https://github.com/PanicMako/cutroom/actions/workflows/ci.yml) · [Desktop builds](https://github.com/PanicMako/cutroom/actions/workflows/release-shell.yml) · [Releases](https://github.com/PanicMako/cutroom/releases)

Cutroom is a local-first video studio built in Rust with egui and wgpu. Turn a shoot into several editable cuts, compare them and export movies, subtitles, covers and posting copy. Chat with your own ACP agent or use offline auto-edit without a login.

![Video quick tools with a preview, scene inspector, captions and audio aligned on one timeline](docs/screenshots/video.png)

The [storyboards](docs/screenshots/versions.png), [side-by-side review](docs/screenshots/review.png), Video timeline and [appearance settings](docs/screenshots/appearance.png) show the sample project in the installed Mac app. The [visual review](docs/screenshots/review/INDEX.md) pairs dark and light screens with the design references.

## Open the app

Use the installer matching your processor. The standalone app runs without a source checkout, Rust or a separate FFmpeg installation. Build products stay out of Git. On a new checkout, follow [Build from source](#build-from-source). The Linux examples use the ARM64 files for version 0.1.0. Substitute your downloaded filename if it differs.

| Platform | Install or update | Remove the app |
|---|---|---|
| Mac | Open the DMG and drag Cutroom into Applications. Choose **Replace** to update. On this Apple silicon build you can also open `dist/Cutroom.app` directly. The local build is ad hoc signed and has no Apple notarization. | Quit Cutroom and move the app to the Trash. |
| Ubuntu 24.04 | Open the matching `.deb` in App Center or use `sudo apt install ./Cutroom-0.1.0-linux-aarch64.deb`. | Use App Center or `sudo apt remove cutroom`. |
| Linux portable | Allow the `.AppImage` file to run as a program, then open it. Replace the file to update. | Delete that AppImage. |
| Linux Flatpak | Open the `.flatpak` bundle in your software center, or run `flatpak install --user --bundle ./Cutroom-0.1.0-linux-aarch64.flatpak`. The Freedesktop 25.08 runtime is required. | Run `flatpak uninstall --user studio.cutroom.desktop`. |
| Windows | Open the EXE for guided setup or use the MSI for deployment. Both install the same app. Use one installer for your processor. | Use **Settings → Apps → Installed apps**. |

Quit before replacing an existing copy. Keep your project folders and local profile to resume work after reinstalling. To remove an individual editor, use **+ → Editors → Manage** inside Cutroom.

On Linux, choose one installer format. To replace a deb with a newer build of the same version, use `sudo apt install --reinstall ./Cutroom-0.1.0-linux-aarch64.deb`. For Flatpak use `flatpak install --user --bundle --reinstall ./Cutroom-0.1.0-linux-aarch64.flatpak`. If the portable copy cannot mount, run `APPIMAGE_EXTRACT_AND_RUN=1 ./Cutroom-0.1.0-linux-aarch64.AppImage`. Full editors require a Vulkan driver with compatible external memory support. Both X11 and Wayland passed the window checks on Ubuntu ARM64 with Mesa software Vulkan. Physical GPU support depends on the driver. Install a desktop file-picker portal on minimal Linux desktops. The deb and AppImage also support Zenity. For Hindi titles and captions install `fonts-noto-core`.

The standalone build includes the sample footage, media tools, Video and Motion. **Your tools** offers Photo and Sound on first launch. Use **+** in the toolbar whenever you want to add Vector, Animation or another editor. An online release downloads optional editors from its signed catalog. A full offline build carries all the archives. For a small local build, keep `Cutroom Editors` beside the Mac application or Linux AppImage. For other installation locations, [choose the folder in Updates](docs/MODULES.md#where-the-editors-come-from). Choose **Offline auto-edit (no AI)** and **Subtitles only** to finish the demo without an account or network connection.

To get the timeline shown above, choose **Try demo**, follow **Brief → Plan versions → Approve and preview**, then switch to **Pro → Video → Quick tools**. Turn on the other four tools in **+ → Editors** to see the complete toolbar.

## Make a first edit

1. Choose **Speech** before importing, then **Drop** a folder of clips or choose **Try demo**. Include `script.md` and matching `.srt` or `.vtt` files if you have them. Open an existing `.cutroom` folder with **Open project**.
2. **Brief** sets the audience, platform, length and style. Choose how to handle each missing shot. Use **−** and **+** to request one to ten versions. Five lets you compare all the story structures.
3. **Versions** shows each proposed cut beside its scenes. Select a card, move a scene earlier or later and check the captions and titles. **Reset version** discards changes to just that cut. **Approve and preview** saves the edits and renders previews.
4. **Review** two cuts in sync. Move the playhead and try “faster here”, or combine the opening, middle and ending of different cuts. Check the change in History and undo it if needed.
5. **Export** creates full-size movies from the originals. **Show exports** opens an in-app player. Switch formats, jump to a chapter or **Copy post**. **Show folder** reveals the movies in `renders/final`.

Use the **Save to** button on Drop or **Cmd/Ctrl + O → Change folder** to choose a location for new projects. Cutroom remembers the folder on this device. **Use default** restores the Cutroom folder in Movies or Videos, then Documents or your home folder if those locations are unavailable. Reconnect a missing drive before importing or choose another location. Existing edits stay in place. Some editor links are absolute, so keep a project in its original location while editing.

**Simple** guides you through Studio. **Pro** groups all enabled workspaces in one switcher. Select a version beside the project name, or choose **…** in that strip when the window is too narrow for every version. The row below changes with the workspace. Edit the timeline, titles, covers, sound, shapes and animations in place. **Apply changes** updates the selected version. Save a cover, artwork or scene with its own save button.

Selecting an editor opens it inside Cutroom. **Quick tools** keeps the document available while you make a plan-level change. **Open in Video** and **Live** use the same pane. Switching tabs keeps the project open. Before Cutroom replaces a document, it checks for unsaved changes. Save in the editor or choose **Save or discard…** to see its own options. See the [editing guide](docs/RENDERING.md#quick-tools) and [window behavior](docs/EMBEDDING.md).

**+ → Performance** controls how long to keep saved editors ready after switching away. Choose **After 10 sec**, **After 15 min** (default) or **Keep open**. Unsaved work stays available. Run with `--on-demand` to start with quick tools and load the professional workspaces only when needed.

Open **Menu → View → Appearance** for dark or light mode, an independent accent and reduced motion. Drag Agent, Project or Activity to either edge. Drag the divider to resize, double-click a tab to collapse the group or choose **Menu → Window → Reset layout**. Each workspace remembers its own layout on this device. The next launch starts in Studio and prepares installed editors in the background. Use **Recent projects** on the start screen or click the project name above your edit to reopen one of the last six projects or show its folder. **Clear list** removes only the saved paths on this device.

| Shortcut | Action |
|---|---|
| Cmd/Ctrl + 1 through 9 | Select Studio or an enabled tool in toolbar order |
| Cmd/Ctrl + , | Open Appearance to choose Blue, Teal, Violet, Amber or Rose |
| Cmd/Ctrl + Shift + O | Open Projects from any workspace |
| Cmd/Ctrl + Shift + E | Go to Export or the next required step |
| Cmd/Ctrl + Shift + A | Toggle the agent panel |
| Cmd/Ctrl + M | Minimize Cutroom, including when an editor has focus |
| Cmd/Ctrl + Shift + M | Manage modules |
| Cmd/Ctrl + / | See the keyboard shortcuts |
| Cmd/Ctrl + Shift + L | Toggle light and dark mode |
| Space | Play or pause the preview |
| Cmd/Ctrl + Z, add Shift to redo | Undo or redo a change to the selected version |

## Privacy and updates

Cutroom selects the first detected ACP adapter and asks before sending any project text. Choose **Offline auto-edit (no AI)** for built-in editing rules without a sign-in. **Speech** on Drop or in Appearance selects English, Hindi, Auto-detect or Subtitles only for new edits. Choose Hindi for Devanagari captions. For exact wording, put `take.srt` beside `take.mp4`. [Local recognition](docs/MEDIA_BRAIN.md#local-transcription) downloads a verified model the first time it needs one. Subtitles only works without a download.

To use [Codex or Claude Code](docs/AGENTS_ACP.md#codex-and-claude-code), open **Menu → Help → Choose an agent**. Use **Get adapter** or **Add agent** if needed. Install Node.js LTS with npm for packages marked **Node.js + npm**. Click **Check connection**. Use **Copy command** to sign in from a terminal, or run `codex login` or `claude auth login` if the CLI is on PATH. Check again and choose **Select**. External agents can share project text and transcripts with their providers.

In **Agent**, type “Add a lower third at 0:04 in V2” and press **Enter**. **Shift + Enter** adds a line. Review the proposed change before choosing **Allow once** or **Decline**. **Stop** cancels the request. **Clear chat** forgets the conversation and keeps your saved edits. Use local style references you have permission to analyze. The [Style Library](docs/STYLE_LIBRARY.md) keeps derived measurements only.

Use **+ → Editors** to install tools, switch them on or off, and compare installed versions with available releases. **Manage** includes reinstall, update, rollback and deletion. Deleting a downloaded editor frees its files. The two built-in copies remain part of the signed app. Your projects and settings survive removal.

Choose **+ → Updates → Check for updates** to verify the catalog. In an online release, download the app update, choose **Prepare update**, then **Restart now** when your documents are saved. On a supported installation you can restore the previous version from the same panel. System-managed Linux packages use their normal installers. See [Modules](docs/MODULES.md) and [Releases](docs/CI.md).

For a fresh build from your own GitHub repository, choose **Actions → Release desktop → Run workflow**. Select a branch and a target. In the completed run's **Summary**, choose **Download Cutroom** for your computer. Extract the archive and use the installer above. The included **Read me.txt** identifies the exact source commit, even if two builds have the same version. The **automatic** build uses the configured online feed if available. Choose **offline** to include all six archives. Repository artifact permissions control who can download the build. Manual builds leave the release feed unchanged. See [Build a branch](docs/CI.md#build-a-branch).

## Build from source

Use stable Rust with rustfmt and Clippy, Git, Python 3.11 or newer, just, a C/C++ toolchain, CMake, pkg-config, Clang, and FFmpeg 6.1 or newer with ffprobe and libx264. The [native setup action](.github/actions/prepare/action.yml) lists the platform libraries. The first build downloads locked dependencies and editor archives. Provision extra disk space for the six separate release builds.

```sh
just cli-tools
just fixtures
cargo build --release --workspace --locked
target/release/cutroom-cli run --demo --agent rules --versions 1 --out out/example
```

To use every tool in a development checkout, also fetch and build the pinned desktops. `just desktop video motion` builds just the two defaults. Compiled editors go under `third_party/bin`. Upstream checkouts stay unchanged.

```sh
just sources
just patch-check
just desktop
target/release/shell
```

After building the six desktops, run `just media-tools`, then `just package-local --native`. The small installer includes Video and Motion. Keep the matching `Cutroom Editors` folder for the optional workspaces. It is in `dist/installers` on Linux and `dist` on Mac and Windows. For one full offline installer use `just package-offline --native`. Both compile the local catalog’s public key into that build. See [CI and packaging](docs/CI.md#standalone-builds) for verification, online releases and platform signing.

The packaged Mac CLI is `Cutroom.app/Contents/MacOS/cutroom-cli`. Use an output directory outside the source folder.

```sh
target/release/cutroom-cli run --in /path/to/shoot --out /path/to/edits --agent rules --versions 5 --full-pack
```

## Verify a checkout

| Command | Coverage |
|---|---|
| `just build && just test` | Release workspace and test suite |
| `just contracts` | Real headless operations for all six pinned editor CLIs |
| `just e2e` | Five distinct cuts through the local scripted ACP agent, with media verification |
| `just edit-check && just e2e-full` | Saved editor changes, review, undo and redo, templates and multi-format delivery |
| `just ui-smoke && just workspace-check` | GPU screenshots, timing, Studio flow, six interactive workspaces and draft protection |
| `just single-window-check` | Verify native window and Dock or taskbar counts, six GPU panes, warm switching, input, resize and crash recovery |
| `just embed-check` | Check Live preview, minimize, restore, unsaved changes, crash recovery and automatic retirement in Video |
| `just design-check` | Replay Studio, quick tools, document safety and the six editor panes in both themes, check native window handles and indexing latency, then rebuild the review plates. Requires a desktop and Pillow for `python3`. |
| `just module-e2e` | Signed local downloads, lifecycle, rollback and playback with only the defaults |
| `just store-check` | Native update progress, cancellation, rollback, deletion and reinstall with a signed local feed |
| `just updater-check` | Verify app replacement, cancellation and recovery in a disposable installation |
| [Installed package check](docs/CI.md#standalone-builds) | All six editors, offline reinstall and a five-cut export from a standalone build |
| `actionlint && just ci-local` | Host CI and the simulated release feed |
| `just watch-check` | Real pinned Video build and isolated update rehearsal |
| `just watch-matrix-check` | All six pinned builds, contracts, window verification, packaging and temporary signed installs on this host |
| `just e2e-real-agent` | Explicit external ACP session, which may incur provider charges |
| `just acp-check` and `just acp-ui-check` | Test both Codex and Claude connections and native picker results without a model prompt |
| `just acp-setup-check` | Verify both providers, runtime requirements, search and compact controls with the current ACP Registry |
| `just acp-install-check` | Install Codex and Claude in a fresh native picker, check their sign-in guidance and remove both temporary installations |
| `just acp-tools-check` | Verify that both real adapters discover all nine editing services without sending a model prompt |
| `just acp-registry-check` | Install both adapters in a disposable profile and check them with the packaged CLI |
| `just acp-transport-check` | Exercise a complete edit through Codex and Claude with local test responses. Add `--registry` for fresh adapters |
| `just real-chat-check codex` or `just real-chat-check claude` | Verify one approved, timed edit using that provider. May incur charges |

The checks requiring all editors use the complete development setup above. See [Progress](PROGRESS.md) for measured results, platform coverage and known gaps. [Architecture](docs/ARCHITECTURE.md) maps the crates. [Branding](branding.toml) controls the display name, colors and icon. The app credits its editor dependencies in About and retains their licenses and attribution in each bundle.
