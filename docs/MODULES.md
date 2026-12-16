# Editors, agents and updates

## Managing your tools

Open **+** at the end of the toolbar. **Editors** lists each tool with its version and installation status. **Pro** shows the enabled tools in the toolbar. You can use **Simple** to work through Studio without opening a desktop editor.

| Tool | Availability in a fresh install | Purpose |
|---|---|---|
| Video | Included | Timelines, captions and delivery |
| Motion | Included | Titles and graphics |
| Photo | Recommended at first launch | Layered covers |
| Sound | Recommended at first launch | Music and effects mixing |
| Vector | Optional | Editable shapes and logos |
| Animation | Optional | Keyframed scenes |

Select **Install** or expand **Manage**. An open full editor has a **Session open** badge. Save in that editor first. Use **Close session** to release it. Finish any exports before changing the installation.

**Sessions** shows the documents open in full editors. Resume a session, close it after saving, or change how long to keep saved editors running after you switch away. This preference is local to the device. Photo and Animation need manual closure because they cannot confirm that every document is saved through the current control protocol.

| Action | Result |
|---|---|
| Install | Verify the newest compatible archive and check its command catalog before activation. |
| Disable | Hide the tab and block desktop and headless launches. Keep the files. |
| Enable | Check the installed files and make the tool available again. |
| Uninstall | Delete managed copies. A bundled copy stays in the read-only app and is marked as removed for this profile. Projects and settings remain. |
| Reinstall | Restore the last version when possible, or offer a compatible newer one. A removed default tool can be restored directly from the app. |
| Update | Stage and verify the replacement. Restore the previous activation if its health check fails. |
| Roll back | Reactivate the previous working installation. Keep only the current and previous managed versions. |

If a project needs an unavailable editor, install or enable it from the prompt or choose **Keep viewing**. Existing previews and deliveries stay playable. With only the defaults enabled, Video mixes effects on A3 and music on A4, ducks under dialogue and produces three still covers. Install Photo before exporting to get layered PSDs.

**Agents** manages registry adapters independently of editors. An adapter can be installed, disabled, enabled or removed. The user's own command-line installation and its login are left alone. See [Agents](AGENTS_ACP.md).

## Choosing an update

**+ → Updates → Check for updates** verifies the catalog on demand. The offline distribution reads its included archive list. Its temporary publisher key signs only this build. To change the application itself, install a newer build. A copy built with a signed HTTPS feed also offers compatible newer editors and native app installers. See [Releases](CI.md).

Select an editor's **Update** to activate it. For the app itself, select a download. The client rechecks the signed offer before transfer, verifies the file length and SHA-256, then moves the complete installer into the profile's `updates` folder. **Stop download** discards the partial file. Open the folder from the app and quit before starting the installer. Cutroom never runs an installer automatically.

## Storage and trust

- `modules/index.toml` pins each repository, tag, commit and platform CLI archive digest. `module.toml` inside an editor bundle identifies its upstream origin, semantic version, shell API range, supported embedding tiers, intents and icon. The version suffix `+cutroom.2` identifies this revision of the integration.
- A minisign signature authenticates `index.json`. The index repeats the module metadata and supplies URLs, byte counts and SHA-256 digests for each target. The archive omits its own digest. See the [manifest and catalog types](../crates/module-manager/src/catalog.rs). Installation verifies both copies of the metadata, archive entries, executable architecture, API compatibility, licenses and attribution.
- The shell trusts the public key compiled from `CUTROOM_INDEX_PUBLIC_KEY` or `modules/index.pub`. A runtime `CUTROOM_INDEX_URL` overrides the address only. HTTPS and absolute local file URLs are supported. HTTP is restricted to numeric loopback addresses for tests. The highest authenticated revision is recorded per publisher, including after a tool is removed or a mirror changes.
- The development catalog in `modules` describes the original macOS arm64 snapshot. Its artifacts are in the ignored `dist/modules` folder on the build machine. The private key was discarded. An offline installer gets a fresh, separate catalog. Distribution publishers must provide their own key.
- The platform's local application data directory holds `modules/<id>/<version>`, active records under `module-state`, editor profiles under `editors` and local appearance and layout settings. Unix switches a relative `current` symlink atomically. Windows atomically replaces a pointer file. A shared process lock prevents replacement during use.
- `CUTROOM_DATA_DIR` selects another profile. `CUTROOM_MODULE_DIR` points to a read-only tree with a `bin` subdirectory per editor. Development builds also discover executable pairs in `third_party/bin`. Packaged copies resolve tools relative to their own executable.

Use `just module-e2e` to rehearse installation, removal, recovery, integrity failures, missing editors and signed updates on loopback with a disposable profile. `just package-offline --native` also tests all four optional installs from the packaged app.
