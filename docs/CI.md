# Building and releasing Cutroom

The [runner matrix](../.github/matrix.json) is shared by all four workflows and the local release tools. Each row builds natively. The [GitHub-hosted runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) lists supported labels.

| Platform | Runner | Installer | Five-version CI render |
|---|---|---|---|
| macOS arm64 | `macos-26` | DMG | Yes |
| macOS x64 | `macos-26-intel` | DMG | |
| Windows x64 | `windows-latest` | EXE and MSI | |
| Windows arm64 | `windows-11-arm` | EXE and MSI | |
| Linux x64 | `ubuntu-24.04` | AppImage, deb, Flatpak and manifest | Yes |
| Linux arm64 | `ubuntu-24.04-arm` | AppImage, deb, Flatpak and manifest | |

## Development checks

Use Rust stable, Clippy, rustfmt, Git, just, Python 3.11+, actionlint, FFmpeg and ffprobe. Install the [native platform dependencies](../.github/actions/prepare/action.yml) before building. Run `actionlint && just ci-local` from the repository root. The same [CI driver](../scripts/ci.py) runs on pushes and pull requests. It checks the release scripts, formatting, strict Clippy, the locked release build, six pinned CLI archives, fixtures, workspace tests, all-feature shell tests and the render on selected rows. The local driver additionally runs a matching Linux job via `act` if installed. The window and timing checks run separately. Mac diagnostics stay behind ordinary windows.

[Native CI](../.github/workflows/ci.yml) also checks workflows with actionlint and the media build recipe with ShellCheck. Swatinem/rust-cache and sccache reuse Rust artifacts. Media tools cache separately by target and build recipe. Tests use isolated profiles and the scripted ACP agent. Provider accounts are unnecessary.

The [Cargo configuration](../.cargo/config.toml) disables build-machine CPU tuning for Whisper. Metal stays enabled on Mac. The Windows jobs use the matching x64 or ARM64 LLVM installation to generate bindings for the native C runtime. On ARM64 the build uses Ninja and clang-cl with `CXXFLAGS_aarch64_pc_windows_msvc=-EHsc` for the speech engine’s C++ exception handlers. Running with `WHISPER_DONT_GENERATE_BINDINGS` set selects an incompatible structure layout on Windows. Remove that variable and run `cargo clean -p whisper-rs-sys` if changing toolchains.

Windows ARM64 builds also require Ninja and the LLVM `clang-cl.exe` compiler. The pinned ggml CPU backend rejects Microsoft's C compiler on ARM. The [Windows setup](../scripts/windows_llvm.py) selects clang-cl for CMake with the Windows SDK and Visual Studio ABI. The Rust toolchain remains `aarch64-pc-windows-msvc`.

- `just watch-test` exercises a loopback GitHub API with lightweight and annotated tags, all architecture digests, patch failures, contracts, failed uploads, failure issues and stale pins. It also checks the installer layouts and the offline signing boundary.
- `just watch-check` needs the pinned Video sources and all six CLIs. It drives a simulated newer release through a real patch, release build, full adapter contract suite, archive, temporary signature, install and health check. The next scan must find nothing. Changes stay inside a scratch directory.
- `just watch-matrix-check` builds all six locked desktops in pairs, cleans the generated desktop build cache between pairs, runs the contracts and native window audit, then packages, signs and installs all six archives in isolated profiles. It uses a loopback release service. No credentials or public repository are needed.
- `just updater-check` checks download identity, consent, rollback and recovery. On a Mac it tests real signed disposable bundles and disk images. Set `CUTROOM_TEST_DMG` to an absolute path to repeat the upgrade and rollback test with the matching locally built, ad hoc signed DMG. On Linux the test first rejects a signed replacement that fails the version check. Set `CUTROOM_TEST_APPIMAGE` to the matching AppImage to check its actual startup, activation and rollback in a private folder. Use `APPIMAGE_EXTRACT_AND_RUN=1` on systems without FUSE.
- `cargo test -p xtask release` covers the target matrix, immutable releases, signatures and malformed inputs. `just module-e2e` checks activation over loopback and the two-editor fallback.

## Standalone builds

`just media-tools` fetches the locked FFmpeg and x264 sources, verifies their hashes, builds FFmpeg and ffprobe with networking disabled, and saves the corresponding archives, recipe and licenses. The desktop uses its private binaries even with a minimal Finder PATH. The app includes its sample project, interface font notice, and per-editor attribution and licenses.

1. Run `just cli-tools`, `just sources` and `just patch-check`. Run `just desktop` to build all six editors from temporary source trees with locked dependencies. To limit scratch space, build a pair at a time and run `cargo clean --target-dir target/craft-desktop` between pairs. Completed binaries stay in `third_party/bin`. On low-memory machines use `CARGO_BUILD_JOBS=1 just desktop photo vector` for the two largest editors.
2. Use `just package-local --native` to create a small local app and a matching `Cutroom Editors` folder in `dist/installers` on Linux or `dist` on Mac and Windows. It signs a fresh catalog using a key generated in memory. Only the public key is compiled into the app. Keep that folder beside the Mac app or Linux AppImage, or [select it in Updates](MODULES.md#where-the-editors-come-from). Move an older folder aside before building a new pair. Never mix archives from different signing runs.
3. Find the installer in `dist/installers`. Local Mac builds also keep `dist/Cutroom.app`. The `--native` option checks the first-run window, demo indexing, appearance persistence and any available offline installs with a private profile. On macOS it checks the read-only DMG first. After placing the signed editor folder beside the local app, it starts a fresh profile and verifies all four optional installations. To repeat this check and exercise full export and update recovery, run these commands.

```sh
python3.13 scripts/verify_package.py --native dist/Cutroom.app/Contents
CUTROOM_TEST_EDITORS="$PWD/dist/Cutroom Editors" target/release/xtask installed-check dist/Cutroom.app/Contents
CUTROOM_TEST_DMG="$PWD/dist/installers/Cutroom-0.1.0-macos-aarch64.dmg" just updater-check
```

For one fully offline installer, use `just package-offline --native`. It places the signed archives in the app. In both local variants the private key is discarded. Neither command uses publisher credentials or overwrites the development key. Run the matching release verifier before another build changes the compiled public key.

For a network distribution, build the two defaults using `just desktop video motion`. Set both `CUTROOM_INDEX_PUBLIC_KEY` and `CUTROOM_INDEX_URL` when running `just package`. The URL must serve signed metadata and the public key must match the publisher. Platform signing can also operate on an existing stage. For example, use `python scripts/package_offline.py --stage dist/stage` and then `python scripts/package.py --stage dist/stage` with a fresh staging directory.

The Mac job checks linked libraries and rejects a deployment target later than macOS 11.0 in any executable slice. It signs nested executables and the app, builds a compressed DMG, verifies it, mounts it read-only and runs an installed edit. Checking the deployment metadata alone cannot establish compatibility with older hardware or operating systems.

Windows builds use WiX 5.0.2 and its matching bootstrapper extension. The [setup action](../.github/actions/prepare/action.yml) installs both. For a local build, run `dotnet tool install --global wix --version 5.0.2` followed by `wix extension add --global WixToolset.Bal.wixext/5.0.2`. Use the native Rust toolchain for the chosen processor.

The Windows job builds the MSI, performs an administrative extraction and runs the same edit. A guided setup EXE packages that tested MSI for offline use. The verifier checks the EXE processor type and extracts the payload, requiring one MSI with an identical SHA-256 digest. Only the MSI owns the visible uninstall entry. A configured publisher signs both downloads, the embedded engine and the application programs. The update feed continues to use the MSI so the updater can restore an earlier version.

Linux validates the desktop entry and AppStream metadata with `desktop-file-validate` and `appstreamcli`. It verifies exports from an unpacked deb and an extracted AppImage. It also builds a Flatpak bundle from the same checksummed deb and checks the packaged CLI inside the Flatpak build environment. See [the Linux packaging step](../.github/workflows/release-shell.yml) for dependencies. The job installs the Freedesktop 25.08 SDK and runtime after releasing compiler storage. The deb targets Ubuntu 24.04 or compatible systems. The AppImage requires a compatible glibc and graphics stack.

The verifier rejects extra editors and the scripted peer in the shipping payload, exercises the installed health check and registers a separate test adapter outside the package. The installed edit runs with a new data directory, a path containing spaces and no developer overrides. It checks a 360-frame preview and master, H.264, AAC, captions, three covers and the editable timeline files. It uses bundled Video and Motion even if another editor is installed in your regular profile. On Linux, `--native` also opens two clean profiles without XDG user directories and checks that the demo saves under the home folder and in a user-selected folder with a Hindi name. A separate local build also runs the actual portable launcher from an unrelated working directory. It must open the demo, locate the adjacent signed catalog, install all four optional editors and show all seven personas.

For a full offline rehearsal, run `target/release/xtask installed-check dist/Cutroom.app/Contents` immediately after `just package-offline` on a Mac. On Linux or Windows, pass the unpacked directory containing `bin` and `Resources`. The build that staged the app also built this verifier with the matching public key. A verifier from a different build rejects the catalog.

The rehearsal installs the four extras, disables and enables all six editors, then exports five versions in three formats with only the packaged tools on PATH. It removes and reinstalls both Photo and Video and checks the previously saved movies, timelines and layered covers. The temporary profile is deleted and the edit remains in `out/installed-check`. The two release rows that render five versions run this check on the staged offline payload before platform signing.

With the standard Codex and Claude ACP adapters installed, add `--agents` to `installed-check` to exercise both through the packaged CLI. This optional local check expects five MCP services before installation and nine after all editors are enabled. On Unix it starts with a minimal system PATH. Only the adapter paths are registered in the temporary profile. No model prompt is sent. The normal CI job remains independent of provider installations.

On an interactive desktop, add `--window` to open the completed edit inside the installed app. This runs the same OS window, tab switching, input, resize and crash recovery checks as `single-window-check`. It also checks the saved edit guidance, selects V5 at minimum window width and returns to V1, then verifies the original movie digest after the window closes. Captures and native observations stay in the run's `window` directory. Both options can be used together.

```sh
CUTROOM_TEST_EDITORS="$PWD/dist/Cutroom Editors" target/release/xtask installed-check --agents --window dist/Cutroom.app/Contents
```

## Build a branch

Once [Release desktop](../.github/workflows/release-shell.yml) is on the repository's default branch, use **Actions → Release desktop → Run workflow**.

1. Choose the branch you want to try. Pick one of the six targets above or **all**. The default is **macos-aarch64** for Apple silicon.
2. Choose **automatic**, **online** or **offline**. Automatic uses the signed network feed when the repository has a public key. Online requires that key. Offline builds two additional editor pairs per target and includes all archives. The installer job runs native CI, rebuilds production executables without test features, builds Video and Motion, then checks a demo export from the package.
3. Open the run's **Summary** and choose **Download Cutroom** for your computer. The same archive appears under **Artifacts** as `shell-<target>`, for example `shell-macos-aarch64`. The `optional-` artifacts are build inputs.
4. Extract the archive. **Read me.txt** identifies the exact commit and contains installation instructions. Verify the files with `shasum -a 256 -c SHA256SUMS` on Mac or `sha256sum -c SHA256SUMS` on Linux. On Windows compare `Get-FileHash -Algorithm SHA256 -Path *.exe,*.msi` with the value in `SHA256SUMS`. These checks detect file corruption. Only install builds from repositories you trust.
5. Quit the old copy and [install the app](../README.md#open-the-app). Keep your projects and local settings. If you build frequently from the same branch, use the commit in the summary to identify the copy you downloaded. The MSI accepts a replacement with the same three-part version and architecture. Windows uses separate upgrade codes for x64 and ARM64.

Manual jobs never receive the signing secrets. An online branch build trusts the configured feed. An offline job creates its own one-use publisher. The Mac build is ad hoc signed and the Windows build is unsigned. This path uses no release signing credentials, creates no release, and leaves the module pins and public catalog untouched. Workflow artifacts are retained for seven days, subject to repository limits. Anyone with artifact access to the repository can download them.

## GitHub releases

### Repository configuration

The [public repository](https://github.com/PanicMako/cutroom) has Actions enabled. Publishing standalone installers works without signing secrets. Automatic updates require the signed channel below. For a separate publisher, create a new GitHub repository with a public release and feed location. Run the following once from the intended source repository, replacing `OWNER` and `REPO`. If an origin already exists, verify its destination before publishing. These commands publish the local source history.

```sh
git remote add origin git@github.com:OWNER/REPO.git
git push -u origin main
```

1. Set the default branch to `main` or the actual source branch you pushed. Enable **Issues**, **Actions** and GitHub Releases. Allow the pinned actions from the [workflows](../.github/workflows/) and [native setup](../.github/actions/prepare/action.yml). Let the workflows request the permissions below.
2. Under **Settings → Actions → General → Workflow permissions**, enable **Allow GitHub Actions to create and approve pull requests**. The weekly job opens a PR for review. It never approves or merges it. Check organization rules if the option is unavailable.
3. Allow the publisher's `GITHUB_TOKEN` to write release assets, tags, `cutroom/weekly-*` branches and the separate `cutroom-feed` branch. Grant pull-request write access to the weekly publisher and issue write access to its failure job. Reader and native jobs use contents read access. No personal access token is needed. The first successful publication creates the feed branch. Keep its history fast-forward only.
4. Weekly updates leave the source branch for human review. The manual single-editor publisher and tagged desktop publisher update the source catalog directly. Those two publishers need permission to fast-forward the default branch alongside the channel. If your repository requires every change to go through review, arrange an approved release identity or keep those direct publishers disabled. Protect the release tags and restrict who may change the workflows and use signing credentials.
5. Use **Settings → Secrets and variables → Actions** to configure the following values. Keep all private keys, certificates and passwords outside this repository. The supplied `modules/index.pub` belongs to a development snapshot with no retained secret key. Use your own signing pair for the first public release.

| Repository variable | Required value |
|---|---|
| `CUTROOM_INDEX_PUBLIC_KEY` | The single 56-character base64 public-key line from your minisign public key. Omit its comment. Required for the online build and weekly channel. |
| `CUTROOM_INDEX_URL` | Optional public HTTPS override ending in `/index.json`. With no override, builds use `https://raw.githubusercontent.com/OWNER/REPO/cutroom-feed/public/index.json`. |
| `CUTROOM_NATIVE_RUNNERS` | Optional JSON object assigning individual weekly targets to native runner labels. Unspecified targets use the matrix defaults. |

| Actions secret | What to store |
|---|---|
| `INDEX_SIGNING_KEY` | Full contents of the matching **unencrypted** minisign secret key, including the header and line breaks. Only the publishing job needs it. |
| `APPLE_CERTIFICATE` | One base64 line containing a Developer ID Application PKCS#12 export with private key. |
| `APPLE_CERTIFICATE_PASSWORD` | Password for the PKCS#12 export. |
| `APPLE_ID` | Apple account authorized to submit builds for notarization. |
| `APPLE_TEAM_ID` | Team matching the Developer ID certificate. |
| `APPLE_PASSWORD` | App-specific password for the notary account. |
| `WINDOWS_CERTIFICATE` | One base64 line containing the Windows code-signing PFX with private key. |
| `WINDOWS_CERTIFICATE_PASSWORD` | Password for the PFX export. |

Generate the minisign pair on a trusted system with `minisign -G -W -p /private/location/cutroom.pub -s /private/location/cutroom.key`. Use an existing protected directory outside the checkout and back up the private key securely. The signer checks the public key and refuses to rotate an established publisher. Do not include key material in job output. Use the GitHub settings interface or a secrets manager to provision the secret. Provider logins for Codex and Claude are unnecessary for CI.

The HTTPS client requests the index and its adjacent `index.json.minisig`. A custom URL must mirror both signed files unchanged. Make sure the release assets are also readable without authentication. The workflow writes the GitHub channel branch. It cannot publish to an arbitrary mirror without a separately configured sync. A private GitHub source repository alone cannot provide these anonymous downloads.

### Native runners

The weekly audit requires an interactive desktop and a working [GPU sharing backend](EMBEDDING.md). Standard hosted workers may lack a compatible GPU, driver or visible desktop session. Linux workers provision Xvfb and Openbox when a display is absent. A virtual display alone does not guarantee Vulkan external memory. For an unsupported runner, provision an isolated native runner with a logged-in desktop and set a matching label. This example overrides three targets.

```json
{
  "macos-aarch64": "cutroom-arm-mac",
  "windows-x86_64": "cutroom-x64-d3d12",
  "linux-aarch64": "cutroom-arm-vulkan"
}
```

Each override must be one label for the required OS and processor. The worker compares its Rust host triple with the target. Use clean, dedicated workers without local credentials because the build executes upstream tools. Never send untrusted pull requests to a runner holding signing keys.

### Weekly editor channel

Run **Actions → Weekly editor releases → Run workflow** from the default branch to seed the feed. The same workflow runs Mondays at 04:17 UTC. The [resolver](../scripts/weekly.py) scans all published releases for the six locked upstream repositories. It ignores drafts, prereleases and non-version tags. It resolves annotated tags to commits, checks the 30 CLI archive digests and rejects a moved pin. Both Macs share a universal CLI archive for each editor.

The scan reads the actual `cutroom-feed` branch and verifies both signatures with the configured public key. A complete, already published combination needs no rebuild even while its PR is open. Otherwise each native job reconstructs [the proposed lock](../modules/index.toml), checks and applies the embed patches in disposable trees, builds all six editors and runs the public adapter contracts and `just single-window-check`. The jobs retain native window records for inspection. Every target must pass. The signing job consumes the 36 archives as data, rebuilds its own signer from the reviewed source, checks for changed pins and verifies every target, file size and digest.

When a new release changes its dependency graph, follow the [lockfile patch procedure](EMBEDDING.md#when-an-editor-changes-its-dependency-graph). A failed patch or locked build keeps the old feed in place. A patch base alone cannot change a release pin.

The publisher signs the assets and indexes, retains prior versions and immutable download URLs, tests the module manager and pushes a review branch. It verifies the draft release inventory before publishing, opens the pin PR and advances `cutroom-feed` last. Only the catalog tree goes on that branch. Review the linked native logs, confirm the tags and merge the pin PR before building a desktop release from those pins.

A failed scan, patch, build, contract, window audit or publication opens one issue linking the job and logs, subject to the configured permissions. The old feed stays live. If failure occurs after uploading assets, a draft, published release, review branch or PR may also exist. Inspect them and the feed head before retrying. Concurrent publishers cannot force-push over a newer channel.

### Desktop and individual editor releases

[Release desktop](../.github/workflows/release-shell.yml) publishes on a `shell-v*` tag matching the workspace version, for example `shell-v0.1.0`. Tag the reviewed default-branch commit. With the configured public key, the installer carries the shell, Video and Motion. The feed supplies optional editors and the next verified app installer. Without a public key the workflow builds the larger offline distribution. The online updater needs a higher shell version. Preserve old installer assets, including both MSI files and their signatures across releases, so rollback continues to work.

[Release editor](../.github/workflows/release-module.yml) accepts an editor ID and a stable `upstream_tag`. Use it for an individual rebuild. Increment `bundle_revision` in the source lock whenever the embedding integration changes at a fixed upstream version. Reusing an already published module version is forbidden. Use the weekly matrix to promote a coordinated six-editor change.

Platform credentials are supplied only to the appropriate tagged installer step. Without a Developer ID identity the Mac package receives an ad hoc signature. Without all three notary credentials it skips notarization. Without a Windows certificate the EXE and MSI are unsigned. The weekly editor archives use detached minisign signatures. These do not replace operating-system code signing. A missing index signing key blocks weekly promotion. The manual editor workflow retains its artifacts and a desktop release can still publish installer checksums without advancing the trusted feed. Verify the full signing setup, codec redistribution obligations, update and rollback on the actual targets before a production launch.

[Progress](../PROGRESS.md) distinguishes local rehearsals, native results and hosted publication.
