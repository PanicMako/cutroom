"""Run a complete edit from a relocated, read-only (where possible) package."""
import argparse
import json
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile

from releases import APP, CARGO, ROOT, VERSION, sha256


def clean_env(folder):
    # In particular, no editor path overrides, downloaded agents, developer
    # defaults, or credentials from the release environment.
    keys = {"HOME", "USER", "TMPDIR", "TEMP", "TMP", "LANG", "LC_ALL", "USERPROFILE",
            "SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT", "LOCALAPPDATA", "APPDATA",
            "DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR", "WAYLAND_DISPLAY"}
    env = {k: v for k, v in os.environ.items() if k.upper() in keys}
    if os.name == "nt":
        env["PATH"] = os.pathsep.join([str(Path(env["SYSTEMROOT"]) / "System32"), env["SYSTEMROOT"]])
    else:
        env["PATH"] = "/usr/bin:/bin"
    env["CUTROOM_DATA_DIR"] = str(folder / "profile")
    return env


def verify_editor_installations(shots, index):
    catalog = json.loads(index.read_text(encoding="utf-8"))
    if shots["offline-updates"]["catalog_revision"] != catalog["revision"]:
        raise ValueError("The installed shell did not verify its update catalog")
    for i, editor in enumerate(["photo", "sound", "vector", "animation"], start=4):
        if shots[f"added-{editor}"]["available"] != list(range(i)):
            raise ValueError(f"Installed {editor} failed its health check")
    if len(shots["all-editors"]["toolbar"]["tools"]) != 7:
        raise ValueError("Missing editor tabs after installation")
    print("Offline store · four verified installs, seven visible tools.")


def verify_local_appimage(image):
    """Run the actual portable launcher, outside the source or catalog folder."""
    image = image.resolve(strict=True)
    index = image.parent / f"{APP} Editors" / "index.json"
    if not index.is_file():
        raise ValueError("Keep the signed editor folder beside the AppImage")
    out = ROOT / "out/package-check"
    out.mkdir(exist_ok=True, parents=True)
    data = Path(tempfile.mkdtemp(prefix="portable launch ", dir=out)).resolve()
    print(f"Checking the portable editor catalog from {data}", flush=True)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        env = dict(clean_env(Path(tmp)), APPIMAGE_EXTRACT_AND_RUN="1", CUTROOM_VERIFY_OFFLINE_STORE="1")
        subprocess.run([image, "--default-check", data, "--output", data / "projects"],
                       cwd=data, env=env, check=True, timeout=300)
        report = json.loads((data / "smoke.json").read_text(encoding="utf-8"))
        if (report["error"] is not None or report["shots"]["bundled"]["available"] != [0, 1, 2]
                or not report["shots"]["first-run"]["native"]
                or not (data / "projects/launch-demo.cutroom/index.sqlite").is_file()):
            raise ValueError("The portable build could not open Studio and its bundled demo")
        verify_editor_installations(report["shots"], index)


def verify_fallback_covers(project, thumbnails, run):
    """The two-editor demo delivers three stills and preserves each original frame."""
    assets = json.loads((project / "assets.json").read_text(encoding="utf-8"))
    registered = {Path(row["path"]) for row in assets
                  if all(isinstance(row.get(k), str) and row[k].strip() for k in ("source", "license"))}
    expected = [Path(f"renders/final/thumbnail-{i}.png") for i in range(1, 4)]
    if [Path(name) for name in thumbnails] != expected:
        raise ValueError("Expected three numbered PNG covers")
    digests = set()
    for i, image in enumerate(expected, 1):
        original = Path(f"craft/photo/cover-{i}.png")
        for relative, size in [(image, (1280, 720)), (original, (1920, 1080))]:
            if relative not in registered:
                raise ValueError(f"Missing cover source or license for {relative}")
            path = project / relative
            if not path.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"):
                raise ValueError("The fallback cover is not a PNG")
            stream, = json.loads(run("ffprobe", "-v", "error", "-of", "json", "-count_frames",
                                     "-show_entries", "stream=codec_name,width,height,nb_read_frames",
                                     path, capture=True))["streams"]
            if (stream["codec_name"] != "png" or stream.get("nb_read_frames") != "1"
                    or (stream["width"], stream["height"]) != size):
                raise ValueError(f"Invalid demo cover or original frame at {relative}")
            digest = sha256(path)
            if digest in digests:
                raise ValueError(f"Duplicate demo cover or original frame at {relative}")
            digests.add(digest)


def verify(content, native=False):
    content = content.resolve()
    resource = content / "Resources"
    tools = content / ("MacOS" if (content / "MacOS").is_dir() else "bin")
    ext = ".exe" if os.name == "nt" else ""
    for name in ["Inter-OFL.txt", "Noto-OFL.txt", "Lucide-ISC.txt", "Feather-MIT.txt",
                 "demo/NOTICE", "media-tools/COPYING-FFmpeg",
                 "media-tools/COPYING-x264", "media-tools/build-media-tools.sh"]:
        if (resource / "licenses" / name).stat().st_size == 0:
            raise ValueError(f"Missing package notice or recipe {name}")
    if {p.name for p in (resource / "modules").iterdir()} != {"video", "motion"}:
        raise ValueError("Only Video and Motion may be preinstalled")
    for app in ["video", "motion"]:
        base = resource / "modules" / app
        for name in ["module.toml", "LICENSE-APACHE", "LICENSE-MIT", "NOTICE", "ATTRIBUTION.md"]:
            if (base / name).stat().st_size == 0:
                raise ValueError(f"Missing {app} notice {name}")
    peer = Path(os.environ.get("CUTROOM_ACCEPTANCE_PEER", CARGO / "release" / ("mock-agent" + ext)))
    peer_hash = sha256(peer)
    if any(p.stem.lower() == "mock-agent" or
           (p.is_file() and p.stat().st_size == peer.stat().st_size and sha256(p) == peer_hash)
           for p in content.rglob("*")):
        raise ValueError("A test agent is present in the shipping payload")
    for name in [APP, "cutroom-cli"]:
        if b"Scripted agent" in (tools / (name + ext)).read_bytes():
            raise ValueError("Build the shipping shell and CLI without diagnostic features")
    for name in [APP, "cutroom-cli", "cutroom-brain", "cutroom-index", "cutroom-mcp", "cutroom-updater",
                 "ffmpeg", "ffprobe"]:
        if not os.access(tools / (name + ext), os.X_OK):
            raise ValueError(f"Missing package executable {name}")
    folder = ROOT / "out/package-check"
    folder.mkdir(parents=True, exist_ok=True)
    # Spaces exercise process arguments and the editor file grants.
    data = Path(tempfile.mkdtemp(prefix="clean profile ", dir=folder)).resolve()
    env = clean_env(data)
    print(f"Checking installed tools from {data}", flush=True)

    def run(tool, *args, capture=False, environment=env):
        result = subprocess.run([tools / (tool + ext), *args], cwd=data, env=environment, check=True,
                                timeout=300, stdout=subprocess.PIPE if capture else None)
        return result.stdout

    run(APP, "--update-health", VERSION)
    print("Installed health probe passed with both default editors and the updater.", flush=True)
    if native:
        # Keep the CLI smoke on a separate, unused profile to exercise the
        # standard two-editor package even after testing optional installs.
        with tempfile.TemporaryDirectory(dir=data) as tmp:
            native_env = clean_env(Path(tmp))
            index = resource / "catalog/index.json"
            if not index.is_file() and sys.platform == "darwin":
                index = content.parent.parent / f"{APP} Editors" / "index.json"
            catalog = index.is_file()
            if catalog:
                native_env["CUTROOM_VERIFY_OFFLINE_STORE"] = "1"
            run(APP, "--default-check", data, "--output", data / "projects", environment=native_env)
            screen = json.loads((data / "smoke.json").read_text(encoding="utf-8"))
            shots = screen["shots"]
            if (screen["error"] is not None or "demo-ready" not in shots
                    or shots["bundled"]["available"] != [0, 1, 2]
                    or not (data / "projects/launch-demo.cutroom/index.sqlite").is_file()):
                raise ValueError("The installed Studio could not open its bundled demo")
            profile = Path(native_env["CUTROOM_DATA_DIR"])
            picker = shots["first-agent"]
            labels = [item["text"] for item in picker["labels"]]
            if ("Offline auto-edit (no AI)" not in labels or "Add agent" not in labels
                    or any("Scripted agent" in text for text in labels)
                    or picker["agent_selection"] != (picker["first_adapter"] or "auto")
                    or picker["agent_confirmed"] or not shots["offline-choice"]["agent_confirmed"]
                    or json.loads((profile / "agent.json").read_text(encoding="utf-8")) != "rules"):
                raise ValueError("Check installed adapter discovery, the picker and offline selection")
            prefs = json.loads((profile / "appearance.json").read_text(encoding="utf-8"))
            if prefs != {"accent": "violet", "light": True, "reduced_motion": False}:
                raise ValueError("Installed appearance settings did not persist")
            layout = json.loads((profile / "layout.json").read_text(encoding="utf-8"))
            if layout != {"pro": True, "panel_hidden": True} or shots["demo-ready"]["panel"]:
                raise ValueError("The installed app did not save the workspace layout")
            speech = json.loads((profile / "speech.json").read_text(encoding="utf-8"))
            project_speech = data / "projects/launch-demo.cutroom/speech.json"
            if (speech != "sidecars" or shots["demo-ready"]["project_speech"] != speech
                    or json.loads(project_speech.read_text(encoding="utf-8")) != speech):
                raise ValueError("The installed app did not respect offline speech preferences")
            recent = json.loads((profile / "recent.json").read_text(encoding="utf-8"))
            if len(recent) != 1 or not Path(recent[0]).samefile(data / "projects/launch-demo.cutroom"):
                raise ValueError("The installed app did not remember the project it just opened")
            print("Native Studio opened the sample, indexed the footage and saved Appearance.")
            if catalog:
                verify_editor_installations(shots, index)
        if sys.platform == "linux":
            # Minimal desktops and Flatpak profiles can omit XDG user directories.
            # Simulate a clean home and a separate, disposable temporary volume.
            with tempfile.TemporaryDirectory(dir=data) as tmp:
                base = Path(tmp)
                home, volatile = base / "home", base / "temporary"
                (home / ".config").mkdir(parents=True)
                volatile.mkdir()
                for name, folder in [("fallback", home / APP), ("selected", home / "मेरे प्रोजेक्ट")]:
                    screen = base / name
                    screen.mkdir()
                    environment = dict(clean_env(screen), HOME=str(home), TMPDIR=str(volatile),
                                       XDG_CONFIG_HOME=str(home / ".config"))
                    profile = Path(environment["CUTROOM_DATA_DIR"])
                    if name == "selected":
                        profile.mkdir()
                        folder.mkdir()
                        (profile / "project-folder.json").write_text(json.dumps(str(folder)), encoding="utf-8")
                    run(APP, "--default-check", screen, environment=environment)
                    target = folder / "launch-demo.cutroom"
                    summary = json.loads((screen / "smoke.json").read_text(encoding="utf-8"))
                    if (summary["error"] or Path(summary["project"]) != target
                            or not (target / "index.sqlite").is_file() or (volatile / APP).exists()):
                        raise ValueError(f"Studio did not keep the {name} project in its permanent folder")
                    print(f"Studio · saved the {name} project under {folder.name} outside temporary storage.")

    unavailable = subprocess.run(
        [tools / ("cutroom-cli" + ext), "run", "--agent", "mock", "--demo", "--out", data / "forbidden"],
        cwd=data, env=env, timeout=30, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if (unavailable.returncode == 0 or b"No usable ACP agent" not in unavailable.stderr
            or (data / "forbidden").exists()):
        raise ValueError("The production CLI must reject the reserved test agent before import")
    print("Production picker and CLI · no bundled agent, test features or scripted provider.")

    # Exercise the installed CLI through an independently registered real ACP
    # transport. Only the disposable profile has the deterministic test peer.
    adapter = data / ("acceptance-peer" + ext)
    shutil.copy2(peer, adapter)
    profile = Path(env["CUTROOM_DATA_DIR"]) / "agents"
    profile.mkdir(parents=True, exist_ok=True)
    (profile / "custom.json").write_text(json.dumps([{
        "id": "acceptance-peer", "name": "Test ACP peer", "command": str(adapter)
    }]), encoding="utf-8")
    run("cutroom-cli", "run", "--agent", "acceptance-peer", "--demo", "--versions", "1", "--out", data / "batch")
    report = json.loads((data / "batch/report.json").read_text(encoding="utf-8"))
    project = data / "batch" / report["project"]
    pack = report["pack"]
    actions = [json.loads(line) for line in (project / "history.jsonl").read_text(encoding="utf-8").splitlines()]
    if not {"write_plan", "preview", "export"} <= {a["action"] for a in actions if a["actor"] == "agent"}:
        raise ValueError("The installed CLI did not complete every stage through ACP")
    if report["agent"] != "acceptance-peer" or report["versions"] != 1 or len(pack["thumbnails"]) != 3:
        raise ValueError("Incomplete demo export")
    verify_fallback_covers(project, pack["thumbnails"], run)
    for name, expected in [("masters", (1920, 1080)), ("previews", (640, 360))]:
        output, = pack[name]
        tracks = json.loads(run("ffprobe", "-v", "error", "-of", "json", "-count_frames",
                                  "-show_streams", project / output["movie"], capture=True))["streams"]
        video, = [t for t in tracks if t["codec_type"] == "video"]
        audio, = [t for t in tracks if t["codec_type"] == "audio"]
        if ((video["width"], video["height"]) != expected or video["codec_name"] != "h264"
                or video["nb_read_frames"] != "360" or audio["codec_name"] != "aac"
                or int(audio["nb_read_frames"]) < 1 or not (project / output["film"]).is_file()
                or "-->" not in (project / output["srt"]).read_text(encoding="utf-8")):
            raise ValueError("Invalid timeline, captions or media in the packaged export")
    print("Installed demo · 360 frames in both renders, H.264, AAC, captions, three distinct PNGs, "
          "registered source frames and editor projects.")
    return project


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("content", type=Path, help="Contents on macOS or the directory containing bin")
    parser.add_argument("--native", action="store_true", help="also exercise the native interface")
    options = parser.parse_args()
    verify(options.content, options.native)
