# Editors, agents and updates

## Manage editors

Open **+** at the end of the workspace switcher and choose **Editors**. Each row shows the installed version, executable size, newest compatible version, transfer size or included build, and current status. **Pro** puts the enabled editors in the switcher. **Simple** keeps the guided Studio workflow available.

| Editor | On a fresh installation | Use it for |
|---|---|---|
| Video | Included | Timelines, captions and delivery |
| Motion | Included | Titles and graphics |
| Photo | Recommended | Layered covers |
| Sound | Recommended | Music and effects mixing |
| Vector | Optional | Editable shapes and logos |
| Animation | Optional | Keyframed scenes |

Choose **Install** beside a missing tool. The progress bar counts verified transfer bytes. **Stop download** cancels a transfer without changing the active copy. Cutroom checks drafts and unsaved documents, closes the affected editor when safe and checks its replacement before opening it. Finish an export before changing a tool it uses. If a document needs attention, complete the save or discard decision inside its pane.

Use **Editors** to update a workspace. Each workspace follows the version you selected in Cutroom, including after a rollback. A separate copy of the same editor on your computer keeps its own update preferences.

| Control | Result |
|---|---|
| On/off switch | Hide or show the workspace. Switching off also blocks headless operations. Files stay on disk. |
| Open | Switch to the editor inside Cutroom. |
| Manage → Delete | Confirm uninstall to remove this profile's downloaded copies including rollback files. The dialog reports how much space they use. Projects, media and settings stay in place. |
| Reinstall | Restore the previous build when available. A newer compatible release can replace an unavailable one. Cutroom refuses silent downgrades. |
| Update | Check and activate the newer build. If its command check fails, restore the previous installation. |
| Manage → Roll back | Return to the last known working editor. Only two managed versions are retained. |

Video and Motion are part of the signed app. Deleting an included editor hides it for this profile. Its files stay inside the app, so you can reinstall the included version without a download. Deleting a downloaded editor frees its managed files. An older build that could open a separate window is marked **Needs repair**. Choose **Reinstall** to get a compatible in-pane version.

When a project needs a missing editor, choose the install or enable action beside its name. **Keep viewing** leaves the previews and exported movies available. With only the two included editors, Video mixes effects on A3 and music on A4, ducks under dialogue and generates three still covers. Install Photo before exporting to get layered PSDs.

**Performance** shows which editors are running and how long to keep saved documents ready after switching workspaces. This preference applies to the current device. Photo and Animation can remain ready until a document change or quit lets them check their open documents. Cmd/Ctrl + M minimizes the entire window.

**Agents** manages registry adapters separately from editors. Disabling or removing a managed adapter leaves your own CLI installation and its login in place. See [Codex and Claude Code](AGENTS_ACP.md#codex-and-claude-code).

## Where the editors come from

- **Online builds** use the publisher's signed HTTPS catalog. **Refresh** rereads it. Only compatible releases for this computer are offered.
- **Local builds with a separate folder** use the matching `Cutroom Editors` folder. Keep it beside `Cutroom.app` on a Mac or beside the original `.AppImage` file on Linux. You can also keep the folder on another drive. To reconnect it, open **+ → Updates → Check for updates → Choose editor folder…**. Select the folder containing `index.json` and the archives. Cutroom remembers this choice for this build and checks it before looking beside the application. It always verifies the signature against the publisher key built into the app. A folder signed by a different publisher will fail verification. Keep the original folder for later reinstalls.
- **Full offline builds** carry the signed archives inside the installer. Only the two defaults are active on first launch. All other workspaces can be installed without a network connection.

Both types of local build use a private signing key generated in memory and discarded after signing. Only the corresponding public key goes into the app. To change Cutroom itself on one of these builds, replace the app with a newer installer and keep the project folders and local profile.

## Update Cutroom

In an online release, open **+ → Updates → Check for updates**. Cutroom verifies the publisher, revision and compatibility before offering a release. Select the download for this machine. Cutroom rechecks the offer and file size, verifies the SHA-256 digest and moves the complete installer to the profile's `updates` directory. You can stop the transfer before it finishes.

Choose **Prepare update**. Keep working while Cutroom checks the package. Choose **Restart now** after saving or resolving open documents. **Cancel** abandons the prepared replacement. The helper waits for a clean shutdown before changing the installation. A failed startup check triggers recovery. After a successful upgrade, **Roll back** in Updates prepares the previous version and asks before restarting.

| Installation | How the replacement works |
|---|---|
| macOS | A writable installed app is exchanged atomically with a verified app from a read-only DMG. The bundle ID, version, signing team and deep signature must match the release. Copy the app off the disk image before updating. |
| Windows | Windows Installer applies the matching MSI and may request elevation. Both versions and their publisher signatures must be available from the project's GitHub Releases for automatic recovery. |
| Linux AppImage | The file must be writable on a filesystem supporting atomic exchange. Keep enough free space for the existing and incoming versions. |
| Linux deb or Flatpak | Use the system software installer or the distribution's update service. Cutroom can verify a download and show its location. |

If in-place installation is unavailable, open the verified download folder and follow the manual instructions. A local ad hoc signed Mac build cannot establish a Developer ID signing team for an automatic migration. Install the first production copy manually. Consult [the status record](../PROGRESS.md) for the platforms tested on hardware.

## Storage and trust

- [The lock](../modules/index.toml) pins each repository, stable tag, immutable commit and CLI archive digest. Each archive's `module.toml` lists its origin, semantic version, shell API range, embedding tiers, intents and icon. The suffix `+cutroom.4` identifies the integration revision with the Vulkan first-frame fix.
- A minisign signature authenticates `index.json`. The index lists each target's URL, length and SHA-256. Installation checks the metadata inside the archive, paths, executable architecture, API compatibility, licenses, attribution and the command catalog. See [catalog validation](../crates/module-manager/src/catalog.rs).
- The compiled public key comes from `CUTROOM_INDEX_PUBLIC_KEY` or the checked-in development key. A runtime `CUTROOM_INDEX_URL` overrides only the address. HTTPS and absolute local file URLs are supported. HTTP is limited to numeric loopback addresses for testing. The highest authenticated revision persists per publisher after removal or a mirror change.
- The historical development catalog in `modules` describes an earlier macOS arm64 release. Its signing key was discarded. Older desktop builds without tier 3 cannot be installed. Use [the build guide](CI.md#standalone-builds) for a current signed local catalog.
- The local application data folder contains `modules/<id>/<version>`, activation records under `module-state`, editor profiles under `editors`, settings and agent registrations. Unix switches a relative `current` symlink atomically. Windows replaces a pointer file. Shared process locks keep installers out while an editor or its CLI is in use.
- `CUTROOM_DATA_DIR` selects a separate profile. `CUTROOM_MODULE_DIR` points to a read-only tree with a `bin` subdirectory per editor. Development builds can also use `third_party/bin`. Installed builds locate their own resources relative to the executable.

Run `just module-e2e` to rehearse signed editor operations on loopback. `just updater-check` exercises app replacement and recovery with disposable files. See [CI](CI.md) for the release configuration.
