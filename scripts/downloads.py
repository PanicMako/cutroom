"""Help users find the right package and identify rebuilds of the same version."""
import argparse
import os
from pathlib import Path
import re

from releases import APP, DIST, TARGETS, VERSION, sha256

LABELS = {
    "macos-aarch64": "Mac with Apple silicon",
    "macos-x86_64": "Mac with Intel",
    "windows-x86_64": "Windows x64",
    "windows-aarch64": "Windows ARM64",
    "linux-x86_64": "Linux x64",
    "linux-aarch64": "Linux ARM64",
}
FORMATS = {"macos": ("dmg",), "windows": ("exe", "msi"),
           "linux": ("AppImage", "deb", "flatpak", "json")}


def filenames(target):
    if target not in TARGETS:
        raise ValueError("Choose a supported desktop target.")
    stem = f"{APP.replace(' ', '-')}-{VERSION}-{target}"
    return [f"{stem}.{ext}" for ext in FORMATS[target.split("-")[0]]]


def guidance(target):
    if target.startswith("macos-"):
        return (f"Open the DMG and drag {APP} into Applications. Choose Replace to update. "
                "This test build is ad hoc signed and has no Apple notarization.")
    if target.startswith("windows-"):
        return ("Open the EXE for guided setup or use the MSI for managed installation. "
                "Choose one file for your processor. Both install the same app. "
                "These test installers are unsigned.")
    return ("Choose one format. Open the deb on Ubuntu 24.04, install the Flatpak bundle, "
            "or allow the AppImage to run as a program. The JSON file is for rebuilding the Flatpak.")


def manual_build(directory, target, commit, online=False):
    if not re.fullmatch("[0-9a-f]{40}", commit):
        raise ValueError("The build needs a full source commit.")
    files = [directory / name for name in filenames(target)]
    # Refuse a mixed output directory before uploading a manual build.
    if set(directory.iterdir()) != set(files) or any(
            file.is_symlink() or not file.is_file() or not file.stat().st_size for file in files):
        raise ValueError("Expected only the complete set of desktop installers for this target.")
    (directory / "SHA256SUMS").write_text(
        "".join(f"{sha256(file)}  {file.name}\n" for file in files), encoding="utf-8", newline="\n")
    (directory / "Read me.txt").write_text(
        f"{APP} {VERSION} for {LABELS[target]}\nSource commit {commit}\n\n"
        f"Quit {APP} before updating. {guidance(target)}\n\n"
        "Keep your project folders and preferences when replacing the app. "
        "Choose Try demo to start. Pro shows the editing tools. "
        + ("Use + in the toolbar to download optional editors from the signed feed.\n" if online
           else "Use + in the toolbar to install the four optional editors offline.\n"),
        encoding="utf-8")


def summary(target, commit, url, online=False):
    if not re.fullmatch(r"https://[^\s()<>\"']+", url) or not re.fullmatch("[0-9a-f]{40}", commit):
        raise ValueError("Check the uploaded artifact URL and source commit.")
    edition = "Video and Motion included, four editors on demand" if online else "six editors available offline"
    return (f"## [Download {APP} for {LABELS[target]}]({url})\n\n"
            f"Version {VERSION} · commit `{commit[:12]}` · {edition}\n\n"
            f"Extract the archive. {guidance(target)}\n\n"
            "The archive includes the full commit and SHA-256 checksums.\n")


def release_notes(repo, tag, files):
    names = {p.name for p in files}
    base = f"https://github.com/{repo}/releases/download/{tag}/"
    lines = ["Choose the download for your computer. Quit the app before updating.", "",
             "| Computer | Installer |", "|---|---|"]
    for target, label in LABELS.items():
        links = []
        for name in filenames(target):
            if name not in names:
                raise ValueError(f"Missing desktop file {name}")
            fmt = name.rsplit(".", 1)[1]
            if fmt != "json":
                links.append(f"[{fmt}]({base}{name})")
        lines.append(f"| {label} | {' · '.join(links)} |")
    lines.extend(["", f"[Installation guide](https://github.com/{repo}/blob/{tag}/README.md#open-the-app)"
                      f" · [SHA-256 checksums]({base}SHA256SUMS)"])
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "summary"])
    parser.add_argument("target", choices=TARGETS)
    options = parser.parse_args()
    commit = os.environ["GITHUB_SHA"]
    online = bool(os.getenv("CUTROOM_INDEX_PUBLIC_KEY"))
    if options.action == "prepare":
        manual_build(DIST / "artifacts", options.target, commit, online)
    else:
        text = summary(options.target, commit, os.environ["ARTIFACT_URL"], online)
        with Path(os.environ["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf-8") as output:
            output.write(text)
