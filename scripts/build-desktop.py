"""Build pinned desktop binaries without modifying the source checkouts."""
import argparse
import hashlib
import mmap
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib

from releases import version

ROOT = Path(__file__).resolve().parents[1]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
PINS = tomllib.loads((ROOT / "modules/index.toml").read_text())["modules"]
LOCKS = tomllib.loads((ROOT / "patches/locks.toml").read_text())
PANE = ROOT / "crates" / "pane"


def build_environment(app):
    env = os.environ.copy()
    env.setdefault("CARGO_PROFILE_RELEASE_LTO", "false")
    env.setdefault("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16")
    env.setdefault("CARGO_NET_GIT_FETCH_WITH_CLI", "true")
    # The engine and UI crates can together exhaust 7–8 GB runners.
    # Only limit the affected builds, and respect an explicit job count.
    if env.get("GITHUB_ACTIONS") == "true" and app in {"photocraft", "vectorcraft"}:
        env.setdefault("CARGO_BUILD_JOBS", "1")
    return env


def patches(app, pin):
    """Select one reviewed dependency diff. Never regenerate the upstream lock."""
    directory = ROOT / "patches" / app
    selected = [directory / "embed.patch"]
    if app in LOCKS:
        tag = pin["tag"]
        bases = LOCKS[app]
        release = version(tag)
        base = max((b for b in bases if version(b) <= release), key=version, default=None)
        if base is None:
            raise ValueError(f"No dependency patch for {app} {tag}")
        if base == tag and bases[base] != pin["commit"]:
            raise ValueError(f"{app} {tag} does not match the reviewed patch commit")
        selected.append(directory / f"lock-{base}.patch")
    return selected


def check_patches(source, selected):
    apply = ["git", "-C", source, "apply"]
    subprocess.run([*apply, "--check", *selected], check=True)
    stats = subprocess.check_output([*apply, "--numstat", *selected], text=True)
    lines = sum(int(n) for row in stats.splitlines() for n in row.split()[:2])
    if lines > 300:
        raise ValueError(f"{source.name} embedding changes exceed the patch budget")
    return lines


def check_launcher(binary):
    """Catch removed launcher hooks before replacing a working editor."""
    with binary.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as data:
        for marker in (b"CUTROOM_SURFACE", b"CRAFT_VERSIONS_FILE"):
            if data.find(marker) < 0:
                raise ValueError(f"{binary.name} lacks {marker.decode()}. Review its launcher contract.")


def prepare(pin, check_only):
    app = pin["repo"].split("/")[-1]
    source = ROOT / "third_party" / app
    selected = patches(app, pin)
    git = ["git", "-C", source]
    for ref in ("HEAD", pin["tag"] + "^{commit}"):
        actual = subprocess.check_output(git + ["rev-parse", ref], text=True).strip()
        if actual != pin["commit"]:
            raise ValueError(f"{app} does not match its module pin")
    lines = check_patches(source, selected)
    print(f"{app} {pin['tag']} at {actual} • {lines} changed lines", flush=True)
    if check_only:
        return
    digest = hashlib.sha256()
    for patch in selected:
        digest.update(patch.read_bytes())
    digest.update(actual.encode())
    for item in [PANE / "Cargo.toml", *sorted((PANE / "src").rglob("*.rs"))]:
        digest.update(item.relative_to(PANE).as_posix().encode())
        digest.update(item.read_bytes())
    fingerprint = digest.hexdigest()
    parent = TARGET / "embed-src"
    parent.mkdir(parents=True, exist_ok=True)
    build = parent / f"{app}-{fingerprint[:16]}"
    if not build.is_dir():
        with tempfile.TemporaryDirectory(dir=parent) as scratch:
            extracted = Path(scratch) / "source"
            extracted.mkdir()
            with subprocess.Popen(git + ["archive", actual], stdout=subprocess.PIPE) as archive:
                with tarfile.open(fileobj=archive.stdout, mode="r|") as files:
                    files.extractall(extracted, filter="data")
                if archive.wait():
                    raise ValueError(f"Failed to read {app} sources")
            subprocess.run(["git", "apply", "--no-index", *selected], cwd=extracted, check=True,
                           env=dict(os.environ, GIT_CEILING_DIRECTORIES=str(extracted.parent)))
            # The path dependency compiles with this editor's own egui fork.
            # Include only source files and keep the upstream lockfile enforced.
            shutil.copytree(PANE / "src", extracted / "cutroom-pane" / "src")
            shutil.copy2(PANE / "Cargo.toml", extracted / "cutroom-pane")
            extracted.rename(build)
    artifacts = TARGET / "craft-desktop"
    # git archive keeps upstream timestamps. A shared Cargo cache can then
    # reuse a build script with the *old* absolute CARGO_MANIFEST_DIR baked
    # into it. Recompile local build scripts whenever this source path changes
    # so translations and contributor notices come from this exact archive.
    stamp = artifacts / f".{app}.source"
    if not stamp.is_file() or stamp.read_text() != str(build):
        for script in build.rglob("build.rs"):
            if script.is_file() and not script.is_symlink():
                script.touch()
    subprocess.run(["cargo", "build", "--locked", "--release", "--target-dir", artifacts,
                    "-p", app], cwd=build, env=build_environment(app), check=True)
    name = app + (".exe" if os.name == "nt" else "")
    check_launcher(artifacts / "release" / name)
    stamp.write_text(str(build))
    output = ROOT / "third_party" / "bin" / name
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        shutil.copy2(artifacts / "release" / name, tmp)
        (Path(tmp) / name).replace(output)
    print(f"Built {output}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="only validate pins and patches")
    parser.add_argument("modules", nargs="*", help="module ids, e.g. video motion (default all)")
    args = parser.parse_args()
    for name in args.modules or PINS:
        prepare(PINS[name], args.check)
