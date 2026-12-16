"""Target, lockfile and release conventions shared by CI and local builds."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
MATRIX = json.loads((ROOT / ".github/matrix.json").read_text())["include"]
TARGETS = {row["target"]: row for row in MATRIX}
LOCK = ROOT / "modules/index.toml"
BIN = ROOT / "third_party/bin"
CACHE = ROOT / "third_party/downloads"
DIST = ROOT / "dist"
CARGO = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
APP = tomllib.loads((ROOT / "branding.toml").read_text(encoding="utf-8"))["name"]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
# Both Macs use the same universal binary. Other releases contain the CLI
# alongside the editor. Only the CLI is taken from these archives.
ARCHIVES = {
    "macos_cli_sha256": ("macos-aarch64", "macos-x86_64"),
    "windows_x64_sha256": ("windows-x86_64",),
    "windows_arm64_sha256": ("windows-aarch64",),
    "linux_x64_sha256": ("linux-x86_64",),
    "linux_arm64_sha256": ("linux-aarch64",),
}


def pins(lock=LOCK):
    return tomllib.loads(lock.read_text())["modules"]


def module_tag(module, upstream_tag, lock=LOCK):
    """A rebuild at a fixed upstream commit needs a new, immutable release URL."""
    version(upstream_tag)
    data = tomllib.loads(lock.read_text())
    revision = data["bundle_revision"]
    if module not in data["modules"] or type(revision) is not int or not 1 <= revision <= 0xffff_ffff:
        raise ValueError("Check the editor id and the bundle revision in the release lock")
    return f"module-{module}-{upstream_tag}-cutroom.{revision}"


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def host():
    rustc = subprocess.check_output(["rustc", "-vV"], text=True)
    triple = next(line.split()[1] for line in rustc.splitlines() if line.startswith("host:"))
    matches = [r for r in MATRIX if r["triple"] == triple]
    if len(matches) != 1:
        raise ValueError(f"No native build configured for {triple}")
    return matches[0]


def desktop_matrix(event, ref, target, public_key, distribution="offline"):
    """Keep standalone builds available. Only a matching version tag can publish."""
    if distribution not in ("offline", "automatic", "online"):
        raise ValueError("Choose automatic, offline or online distribution")
    if distribution == "online" and not public_key.strip():
        raise ValueError("Set CUTROOM_INDEX_PUBLIC_KEY before choosing an online package.")
    if event == "push":
        if ref != f"refs/tags/shell-v{VERSION}" or target:
            raise ValueError("A desktop release needs the matching version tag and all six targets.")
        rows = MATRIX
    elif event == "workflow_dispatch":
        if target != "all" and target not in TARGETS:
            raise ValueError("Choose a supported desktop target.")
        rows = MATRIX if target == "all" else [TARGETS[target]]
    else:
        raise ValueError("Unexpected desktop workflow trigger.")
    pairs = [dict(row, first=first, second=second) for row in rows
             for first, second in [("sound", "photo"), ("animation", "vector")]]
    return {
        "targets": {"include": rows},
        "extras": {"include": pairs},
        "offline": (event == "workflow_dispatch" and distribution == "offline") or not public_key.strip(),
    }


def version(tag):
    if not re.fullmatch(r"v(?:0|[1-9][0-9]{0,8})(?:\.(?:0|[1-9][0-9]{0,8})){2}", tag):
        raise ValueError("Expected a stable release tag of the form v1.2.3")
    return tuple(map(int, tag[1:].split(".")))


def filename(pin, target):
    version(pin["tag"])
    app = pin["repo"].split("/")[-1]
    ver = pin["tag"][1:]
    if target.startswith("macos-"):
        return f"{app}-cli-{ver}-macos-universal.zip"
    if target.startswith("windows-"):
        cpu = "arm64" if target.endswith("-aarch64") else "x64"
        return f"{app}-{ver}-windows-{cpu}-portable.zip"
    return f"{app}-{ver}-{target}.tar.gz"


def checksums(pin, release):
    assets = {a["name"]: a for a in release["assets"]}
    values = {}
    for field, targets in ARCHIVES.items():
        asset = filename(pin, targets[0])
        digest = assets.get(asset, {}).get("digest") or ""
        if not re.fullmatch("sha256:[a-f0-9]{64}", digest):
            raise ValueError(f"Missing GitHub SHA-256 digest for {asset}")
        values[field] = digest[7:]
    return values


if __name__ == "__main__":
    matrix = desktop_matrix(os.environ["GITHUB_EVENT_NAME"], os.environ["GITHUB_REF"],
                            os.getenv("DESKTOP_TARGET", ""), os.getenv("PUBLIC_KEY", ""),
                            os.getenv("DISTRIBUTION") or "automatic")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        for key, value in matrix.items():
            print(key + "=" + json.dumps(value, separators=(",", ":")), file=output)
