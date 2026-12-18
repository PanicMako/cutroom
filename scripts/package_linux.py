"""Turn one native, verified payload into deb, AppImage and Flatpak packages."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from xml.sax.saxutils import escape

from releases import APP, CACHE, ROOT, VERSION, sha256
from verify_package import verify

ID = "studio.cutroom.desktop"
# Immutable release artifacts. Do not follow the continuously published tag.
APPIMAGE = {
    "x86_64": ("ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0",
               "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"),
    "aarch64": ("f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158",
                "00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444"),
}


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def fetch(repo, tag, name, expected):
    folder = CACHE / repo / tag
    folder.mkdir(exist_ok=True, parents=True)
    output = folder / name
    if not output.is_file():
        url = f"https://github.com/AppImage/{repo}/releases/download/{tag}/{name}"
        with tempfile.TemporaryDirectory(dir=folder) as tmp:
            part = Path(tmp) / name
            run("curl", "-fsSL", "--proto", "=https", "--retry", "3", url, "-o", part)
            if sha256(part) != expected:
                raise ValueError(f"Release tool integrity check failed for {name}")
            part.replace(output)
    if sha256(output) != expected:
        raise ValueError(f"Cached release tool is damaged. Remove {output} and retry.")
    output.chmod(0o755)
    return output


def layout(stage):
    image = stage / "AppDir"
    usr = image / "usr"
    dest = usr / "lib/cutroom"
    dest.parent.mkdir(parents=True)
    (stage / "payload").rename(dest)
    (usr / "bin").mkdir()
    for command, exe in [("cutroom", APP), ("cutroom-cli", "cutroom-cli")]:
        (usr / "bin" / command).symlink_to(f"../lib/cutroom/bin/{exe}")
    desktop = usr / "share/applications" / f"{ID}.desktop"
    desktop.parent.mkdir(parents=True)
    desktop.write_text(
        f"[Desktop Entry]\nType=Application\nName={APP}\nExec=cutroom %f\nIcon={ID}\n"
        "Comment=Edit and compare videos locally\nTerminal=false\nCategories=AudioVideo;Video;AudioVideoEditing;\n",
        encoding="utf-8")
    icon = usr / "share/icons/hicolor/512x512/apps" / f"{ID}.png"
    icon.parent.mkdir(parents=True)
    shutil.copyfile(stage / "App.iconset/icon_512x512.png", icon)
    metadata = usr / "share/metainfo" / f"{ID}.metainfo.xml"
    metadata.parent.mkdir(parents=True)
    template = (ROOT / "packaging" / (metadata.name + ".in")).read_text(encoding="utf-8")
    metadata.write_text(template.format(app=escape(APP), identifier=ID, desktop=desktop.name),
                        encoding="utf-8", newline="\n")
    return image, desktop, icon


def portable_desktop(image, desktop):
    # appimagetool 1.9 replaces every ".desktop" in the root filename.
    # Keep the full Flatpak ID on the installed launcher and in the XML.
    root = image / ID
    shutil.copyfile(desktop, root)
    metadata = image / "usr/share/metainfo" / f"{ID}.metainfo.xml"
    metadata.rename(metadata.with_name(root.with_suffix(".appdata.xml").name))


def debian(image, output, arch):
    deb = image / "DEBIAN"
    deb.mkdir()
    cpu = {"aarch64": "arm64", "x86_64": "amd64"}[arch]
    (deb / "control").write_text(
        f"Package: cutroom\nVersion: {VERSION}\nArchitecture: {cpu}\nMaintainer: {APP} maintainers\n"
        "Section: video\nPriority: optional\n"
        "Depends: libc6 (>= 2.39), libgcc-s1, libstdc++6, libasound2t64, libx11-6, libxcb1, "
        "libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libfontconfig1, libvulkan1, zlib1g\n"
        "Recommends: fonts-noto-core, xdg-desktop-portal-gtk | xdg-desktop-portal-backend | zenity\n"
        f"Description: {APP} native video editor\n Plan videos and edit timelines locally.\n")
    run("dpkg-deb", "--build", "--root-owner-group", "-Zxz", "-z4", image, output)
    run("dpkg-deb", "--info", output)
    shutil.rmtree(deb)


def appimage(image, desktop, icon, output, arch):
    expected_tool, expected_runtime = APPIMAGE[arch]
    tool = fetch("appimagetool", "1.9.1", f"appimagetool-{arch}.AppImage", expected_tool)
    runtime = fetch("type2-runtime", "20251108", f"runtime-{arch}", expected_runtime)
    portable_desktop(image, desktop)
    shutil.copyfile(icon, image / icon.name)
    launcher = image / "AppRun"
    launcher.write_text('#!/bin/sh\nexec "$APPDIR/usr/bin/cutroom" "$@"\n')
    launcher.chmod(0o755)
    env = dict(os.environ, ARCH=arch, APPIMAGE_EXTRACT_AND_RUN="1", VERSION=VERSION)
    run(tool, "--runtime-file", runtime, image, output, env=env)
    # Full offline images contain six editors. Release the verification copy
    # before Flatpak stages its own filesystem, and never reuse a stale tree.
    with tempfile.TemporaryDirectory(dir=image.parent) as tmp:
        run(output, "--appimage-extract", cwd=tmp, stdout=subprocess.DEVNULL)
        verify(Path(tmp) / "squashfs-root/usr/lib/cutroom")


def manifest(deb):
    data = json.loads((ROOT / f"packaging/{ID}.json").read_text())
    module, = data["modules"]
    module["sources"][0]["path"] = deb.name
    module["build-commands"].insert(0, f"echo '{sha256(deb)}  package.deb' | sha256sum -c -")
    return data


def flatpak(stage, deb, description, bundle):
    data = manifest(deb)
    description.write_text(json.dumps(data, indent=2) + "\n")
    builder = stage / "flatpak"
    repo = stage / "repo"
    run("flatpak-builder", "--user", "--force-clean", "--disable-rofiles-fuse",
        f"--repo={repo}", builder, description, cwd=stage)
    run("flatpak", "build-bundle", repo, bundle, ID, "master")
    run("flatpak", "build", builder, "cutroom-cli", "--version")


def linux(stage, stem, target, native):
    arch = target.split("-")[1]
    image, desktop, icon = layout(stage)
    run("desktop-file-validate", desktop)
    run("appstreamcli", "validate-tree", "--no-net", image)
    deb, portable, bundle, description = [
        stem.parent / (stem.name + ext) for ext in (".deb", ".AppImage", ".flatpak", ".json")
    ]
    debian(image, deb, arch)
    with tempfile.TemporaryDirectory(dir=stage) as tmp:
        run("dpkg-deb", "-x", deb, tmp)
        verify(Path(tmp) / "usr/lib/cutroom", native)
    appimage(image, desktop, icon, portable, arch)
    flatpak(stage, deb, description, bundle)
    return [deb, portable, bundle, description]
