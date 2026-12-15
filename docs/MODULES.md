# Module system

Every Craft app, and every optional feature pack, is a module the user can install, disable,
enable, uninstall, reinstall, update or roll back independently. The shell itself is small.

## Default set
- Installed by default: Video (FilmCraft) and Motion (EffectCraft).
- Offered on first run: Photo (PhotoCraft), Sound (SoundCraft).
- Optional: Vector (VectorCraft), Animate (AniCraft).
- Not offered (out of scope): PdfCraft, WordCraft, DeckCraft, GridCraft, CADCraft,
  TextureCraft, MaterialCraft, DesignCraft, FigCraft, Craft Anything.

## Manifest (`module.toml`, one per module version)
```toml
id = "video"                     # our id, also the tab id
display_name = "Video"
upstream = { repo = "storytold/filmcraft", tag = "v0.6.0", commit = "<sha>" }
version = "0.6.0+cutroom.1"      # upstream version + our patch revision
shell_api = ">=0.1, <0.2"        # compatible shell API range
embed_tiers = { macos = 3, windows = 3, linux = 1 }
intents = ["timeline.*", "captions.*", "export.mp4", "render.frame_png"]
icon = "icons/video.svg"

[artifacts.macos-aarch64]
url = "https://…/video-0.6.0+cutroom.1-macos-aarch64.tar.zst"
sha256 = "…"
size = 123456789
# also: macos-x86_64, windows-x86_64, windows-aarch64, linux-x86_64, linux-aarch64
```

## Index
`index.json` lists all modules with their versions, signed with minisign (an ed25519 key). The shell
ships the public key. The index URL is configurable; tests use a local HTTP server.

## Actions
| Action | Behavior |
|---|---|
| Install | Resolve compatible version → download → verify sha256 and the index signature → unpack into `modules/<id>/<version>/` → atomically switch the `current` symlink → health check (launch headless and run `command_list`) |
| Disable | Keep the files. Hide the tab, never spawn. Zero RAM |
| Enable | Reverse of disable |
| Uninstall | Stop the process, remove `modules/<id>/`, keep user projects and settings |
| Reinstall | Install the last-used version, or the latest compatible one |
| Update | Install alongside, switch `current`, health check. If it fails, auto-rollback and notify |
| Rollback | Switch `current` to the previous version (keep the last 2) |

Never replace files of a running module. Ask to restart the tab first.

## Missing module in a project
If a project uses a module that's missing or disabled, its rendered outputs still play, the
pane offers "Install Motion to edit these graphics", and nothing is deleted.

## Agents as modules
Agents installed through the ACP Registry appear in the same store under "Agents" with the
same install, disable and uninstall actions (the install method comes from the registry
entry: binary, npx or uvx).

## Local operation

A packaged install includes Video and Motion. The first launch offers Photo and Sound. In
a development checkout, pairs of desktop and CLI binaries in `third_party/bin` also count
as bundled editors. Run `just sources`, `just cli-tools` and `just desktop` to supply all six.
Select **+** to see the installed versions. **Manage** shows available actions. Changing an
open editor asks you to save and close its tab. **Agents** manages registry installations.
The user's own command-line tools and credentials stay outside those installations.

The store uses the platform's local app data folder. `CUTROOM_DATA_DIR` selects a different
profile and `CUTROOM_MODULE_DIR` selects an explicit bundle root. Each app under that root
has a `bin` directory containing the two executables. On Unix the active managed version
is an atomic relative symlink. Windows uses an atomically replaced pointer file so the user
does not need symlink privileges. Uninstalling a bundled editor records a removal in the
profile, keeping the original read-only app package intact.

Set `CUTROOM_INDEX_URL` to an HTTPS index or a fully qualified local file URL. Only numeric
loopback hosts can serve test indexes over HTTP. A shell build pins the public key from
`modules/index.pub` or the build-time `CUTROOM_INDEX_PUBLIC_KEY` override. Changing the URL
does not change trust. The checked-in catalog describes the local macOS arm64 build and
has a disposable development signature. Its matching artifacts live in the ignored
`dist/modules` directory on the build machine. Release publishers supply their own key
pair. Never use the development catalog as the production trust root.

The signed index contains a module's full metadata and per-target artifact hashes. The
archive contains the same `module.toml` metadata with the artifact table omitted to avoid
a self-referential hash. Installation compares both copies and checks size, SHA-256,
archive members, licenses, architecture, API compatibility and the headless command list.
`just module-e2e` builds its own ephemeral publisher, local mirror and isolated profiles.

When Sound is unavailable, Video places effects on A3 and music on A4, with dialogue
ducking. Without Photo, Video provides three PNG stills. Enable Photo before exporting to
get layered PSDs. Reopening a project prompts for its actual editable documents. Existing
movies and previews remain available with missing editors.
