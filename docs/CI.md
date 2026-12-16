# Building and releasing Cutroom

The [runner matrix](../.github/matrix.json) is shared by all four workflows and the local release tools. Each row builds natively. The [GitHub-hosted runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) lists supported labels.

| Platform | Runner | Installer | Five-version CI render |
|---|---|---|---|
| macOS arm64 | `macos-26` | DMG | Yes |
| macOS x64 | `macos-26-intel` | DMG | |
| Windows x64 | `windows-latest` | MSI | |
| Windows arm64 | `windows-11-arm` | MSI | |
| Linux x64 | `ubuntu-24.04` | AppImage, deb, Flatpak and manifest | Yes |
| Linux arm64 | `ubuntu-24.04-arm` | AppImage, deb, Flatpak and manifest | |

## Development checks

Use Rust stable, Clippy, rustfmt, Git, just, Python 3.11+, actionlint, FFmpeg and ffprobe. Install the [native platform dependencies](../.github/actions/prepare/action.yml) before building. Run `actionlint && just ci-local` from the repository root. The same [CI driver](../scripts/ci.py) runs on pushes and pull requests. It checks the release scripts, formatting, strict Clippy, the locked release build, six pinned CLI archives, fixtures, workspace tests, all-feature shell tests and the render on selected rows. The local driver additionally runs a matching Linux job via `act` if installed. UI timing and foreground desktop tests are separate.

[Native CI](../.github/workflows/ci.yml) also checks workflows with actionlint and the media build recipe with ShellCheck. Swatinem/rust-cache and sccache reuse Rust artifacts. Media tools cache separately by target and build recipe. Tests use isolated profiles and the scripted ACP agent. Provider accounts are unnecessary.

The [Cargo configuration](../.cargo/config.toml) disables build-machine CPU tuning for Whisper. Metal stays enabled on Mac. The Windows jobs use the matching x64 or ARM64 LLVM installation to generate bindings for the native C runtime. Running with `WHISPER_DONT_GENERATE_BINDINGS` set selects an incompatible structure layout on Windows. Remove that variable and run `cargo clean -p whisper-rs-sys` if changing toolchains.

Windows ARM64 builds also require Ninja and the LLVM `clang-cl.exe` compiler. The pinned ggml CPU backend rejects Microsoft's C compiler on ARM. The [Windows setup](../scripts/windows_llvm.py) selects clang-cl for CMake with the Windows SDK and Visual Studio ABI. The Rust toolchain remains `aarch64-pc-windows-msvc`.

- `just watch-test` exercises a loopback GitHub API with lightweight and annotated tags, all architecture digests, patch failures, contracts, failed uploads, failure issues and stale pins. It also checks the installer layouts and the offline signing boundary.
- `just watch-check` needs the pinned Video sources and all six CLIs. It drives a simulated newer release through a real patch, release build, full adapter contract suite, archive, temporary signature, install and health check. The next scan must find nothing. Changes stay inside a scratch directory.
- `cargo test -p xtask release` covers the target matrix, immutable releases, signatures and malformed inputs. `just module-e2e` checks activation over loopback and the two-editor fallback.

## Standalone builds

`just media-tools` fetches the locked FFmpeg and x264 sources, verifies their hashes, builds FFmpeg and ffprobe with networking disabled, and saves the corresponding archives, recipe and licenses. The desktop uses its private binaries even with a minimal Finder PATH. The app includes its sample project, interface font notice, and per-editor attribution and licenses.

1. Run `just cli-tools`, `just sources` and `just patch-check`. Run `just desktop` to build all six editors from temporary source trees with locked dependencies. To limit scratch space, build a pair at a time and run `cargo clean --target-dir target/craft-desktop` between pairs. Completed binaries stay in `third_party/bin`. On low-memory machines use `CARGO_BUILD_JOBS=1 just desktop photo vector` for the two largest editors.
2. Run `just package-offline`. It generates a temporary minisign key pair in memory, signs a six-editor catalog and compiles its public key into the app. The private key is discarded. The checkout's catalog and any configured publisher credentials are left alone. Two editors are ready on first launch. The four extras install from the bundled archives.
3. Find the installer in `dist/installers`. Local Mac builds also keep `dist/Cutroom.app`. Add `--native` to include the first-run window, demo indexing, appearance persistence and four offline installs in a disposable profile. Keep the window visible during this check.

For a smaller package with Video and Motion, run `just desktop video motion` and `just package`. Configure a signed publisher at build time to enable the other installs in that package. Release builds can separate staging from platform signing with `python scripts/package_offline.py --stage dist/stage` and `python scripts/package.py --stage dist/stage`. Choose an empty staging directory.

The Mac job checks linked libraries and rejects a deployment target later than macOS 11.0 in any executable slice. It signs nested executables and the app, builds a compressed DMG, verifies it, mounts it read-only and runs an installed edit. Checking the deployment metadata alone cannot establish compatibility with older hardware or operating systems.

The Windows job generates native-architecture WiX input, builds an MSI, performs an administrative extraction and runs the same edit. Linux verifies exports from an unpacked deb and an extracted AppImage. It also builds a Flatpak bundle from the same checksummed deb and checks the packaged CLI inside the Flatpak build environment. See [the Linux packaging step](../.github/workflows/release-shell.yml) for dependencies. The job installs the Freedesktop 25.08 SDK and runtime after releasing compiler storage. The deb targets Ubuntu 24.04 or compatible systems. The AppImage requires a compatible glibc and graphics stack.

The installed edit runs with a new data directory, a path containing spaces and no developer overrides. It checks a 360-frame preview and master, H.264, AAC, captions, three covers and the editable timeline files. It uses bundled Video and Motion even if another editor is installed in your regular profile. On Linux, `--native` also opens two clean profiles without XDG user directories and checks that the demo saves under the home folder and in a user-selected folder with a Hindi name.

For a full offline rehearsal, run `target/release/xtask installed-check dist/Cutroom.app/Contents` immediately after `just package-offline` on a Mac. On Linux or Windows, pass the unpacked directory containing `bin` and `Resources`. The build that staged the app also built this verifier with the matching public key. A verifier from a different build rejects the catalog.

The rehearsal installs the four extras, disables and enables all six editors, then exports five versions in three formats with only the packaged tools on PATH. It removes and reinstalls both Photo and Video and checks the previously saved movies, timelines and layered covers. The temporary profile is deleted and the edit remains in `out/installed-check`. The two release rows that render five versions run this check on the staged offline payload before platform signing.

## Build a branch

Once [Release desktop](../.github/workflows/release-shell.yml) is on the repository's default branch, use **Actions → Release desktop → Run workflow**.

1. Choose the branch you want to try. Pick one of the six targets above or **all**. The default is **macos-aarch64** for Apple silicon.
2. Wait for the two optional editor jobs and the installer job for each target. The installer job runs the shared CI checks, builds Video and Motion, verifies the six-editor catalog, and tests a demo export from the package.
3. Open the run's **Summary** and choose **Download Cutroom** for your computer. The same archive appears under **Artifacts** as `shell-<target>`, for example `shell-macos-aarch64`. The `optional-` artifacts are build inputs.
4. Extract the archive. **Read me.txt** identifies the exact commit and contains installation instructions. Verify the files with `shasum -a 256 -c SHA256SUMS` on Mac or `sha256sum -c SHA256SUMS` on Linux. On Windows compare `Get-FileHash -Algorithm SHA256 *.msi` with the value in `SHA256SUMS`. These checks detect file corruption. Only install builds from repositories you trust.
5. Quit the old copy and [install the app](../README.md#open-the-app). Keep your projects and local settings. If you build frequently from the same branch, use the commit in the summary to identify the copy you downloaded. The MSI accepts a replacement with the same three-part version and architecture. Windows uses separate upgrade codes for x64 and ARM64.

Manual builds always use an isolated offline publisher. The Mac build is ad hoc signed and the Windows build is unsigned. This path uses no release signing credentials, creates no release, and leaves the module pins and public catalog untouched. Workflow artifacts are retained for seven days, subject to repository limits. Anyone with artifact access to the repository can download them.

## GitHub releases

[Release desktop](../.github/workflows/release-shell.yml) runs on a `shell-v*` tag that matches the workspace version. The matrix validates the shell, stages the editors, packages each platform and uploads the results to the publisher. Release notes group direct installer links by platform and processor. The Linux JSON file is the Flatpak rebuild manifest. A repository without `CUTROOM_INDEX_PUBLIC_KEY` builds the full offline distribution. With a public key, release apps use the signed HTTPS catalog on the default branch under `modules/public/index.json`. The repository, release downloads and raw feed must be readable by clients.

For offline builds, separate runners compile Sound with Photo and Animation with Vector. Each installer job fetches just its own target's four extra desktops, restores executable permissions, verifies the architecture of each binary and obtains the matching license files from the exact source pins. Photo and Vector default to a single compiler job on Actions to fit smaller runners. The offline publisher collects the installers and checksums. The online publisher also receives the default editor archives for the signed feed.

[Release editor](../.github/workflows/release-module.yml) takes a `module` ID and a stable `upstream_tag` such as `v0.21.1`. It can seed a new public feed with the already pinned releases of Photo, Sound, Vector and Animation. Subsequent runs build just the changing editor on all six target systems. Each verifies the tag and immutable commit, applies the embed patch, runs all adapter contracts and packages the CLI, desktop and notices.

Increment `bundle_revision` in [the release lock](../modules/index.toml) when the integration changes at a fixed upstream version. Run the editor workflow with the same upstream tag. Each revision gets its own GitHub release, such as `module-video-v0.21.1-cutroom.2`. The catalog keeps previously published versions and URLs available for rollback.

[Watch editor releases](../.github/workflows/upstream-watch.yml) runs daily at 04:17 UTC and on manual dispatch. It considers newer stable GitHub releases, ignores drafts and prereleases, and runs the reusable editor workflow serially per editor. A failed scan or release reports an issue linked to its Actions run. A missing signing key leaves the old pin and trusted catalog in place.

Only the publisher job writes release metadata. It checks the current baseline again, verifies every target archive and manifest, signs the individual files and two catalogs, and tests the module manager. The full catalog retains development entries. Only public HTTPS artifacts appear in the client feed. The publisher checks draft release assets before making them public, then pushes the pins and signatures together with a fast-forward update. Allow the Actions bot to update those files on the default branch. If another commit wins the race, inspect the existing release and reconcile the index before retrying. No force push or automatic key rotation is used.

### Repository configuration

| Setting | Use |
|---|---|
| `CUTROOM_INDEX_PUBLIC_KEY` repository variable | Single base64 line from the release minisign public key |
| `INDEX_SIGNING_KEY` Actions secret | Contents of the matching unencrypted minisign secret key, exposed only to the publisher |
| `APPLE_CERTIFICATE` and `APPLE_CERTIFICATE_PASSWORD` | Base64 Developer ID Application PKCS#12 and its password |
| `APPLE_ID`, `APPLE_TEAM_ID` and `APPLE_PASSWORD` | Notary account, team and app-specific password |
| `WINDOWS_CERTIFICATE` and `WINDOWS_CERTIFICATE_PASSWORD` | Base64 code-signing PFX and its password |

Store keys outside the checkout. Configure both index settings for a live release channel. Without the private key, the shell publisher can distribute installers and checksums, and the module job keeps its workflow artifacts. Neither advances the signed feed. Without platform credentials, macOS uses ad hoc signing and skips notarization, and Windows leaves the MSI unsigned. Publishing a production release requires testing on the actual targets and reviewing redistribution obligations for the chosen codecs and dependencies.
