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
