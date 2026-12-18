"""Create a self-contained local build from the six pinned native editors."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from releases import APP, CARGO, DIST, ROOT, VERSION, host
from verify_package import verify, verify_local_appimage

PUBLISHER_ENV = frozenset({
    "INDEX_SIGNING_KEY", "CUTROOM_INDEX_URL", "CUTROOM_INDEX_PUBLIC_KEY",
    "APPLE_CERTIFICATE", "APPLE_CERTIFICATE_PASSWORD", "APPLE_ID", "APPLE_TEAM_ID",
    "APPLE_PASSWORD", "WINDOWS_CERTIFICATE", "WINDOWS_CERTIFICATE_PASSWORD",
    "GH_TOKEN", "GITHUB_TOKEN",
})


def build(snapshot, native, stage=None, separate=False):
    # This channel belongs only to this copy. Never replace the checked-in
    # catalog or copy a release signing key into a local build.
    env = {k: v for k, v in os.environ.items() if k.upper() not in PUBLISHER_ENV}
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "xtask"],
                   cwd=ROOT, env=env, check=True)
    xtask = CARGO / "release" / ("xtask.exe" if os.name == "nt" else "xtask")
    subprocess.run([xtask, "offline-snapshot", snapshot], cwd=ROOT, env=env, check=True)
    release_env = dict(env, CUTROOM_INDEX_PUBLIC_KEY=(snapshot / "index.pub").read_text().strip())
    subprocess.run(["cargo", "build", "--release", "--locked", "--workspace"],
                   cwd=ROOT, env=release_env, check=True)
    if stage is not None:
        # The subsequent CI installer step signs an already built payload.
        # No compiler, editor build or snapshot receives platform credentials.
        args = [xtask, "stage-shell", stage, "--offline-catalog", snapshot]
    else:
        args = [sys.executable, "scripts/package.py"]
        if not separate:
            args.extend(["--offline-catalog", snapshot])
        if native:
            args.append("--native")
    subprocess.run(args, cwd=ROOT, env=release_env, check=True)


def separate_build(work, native):
    folder = DIST / "installers" if sys.platform == "linux" else DIST
    output = folder / f"{APP} Editors"
    if output.exists() or output.is_symlink():
        raise ValueError(f"Move the previous signed editor folder aside first: {output}")
    build(work, native, separate=True)
    work.rename(output)
    if native and sys.platform == "darwin":
        # The mounted DMG only exercises the two bundled editors. Now check
        # the actual pair the user will open, with no source-path override.
        content = DIST / f"{APP}.app/Contents"
        if (content / "Resources/catalog/index.json").exists() or not (output / "index.json").is_file():
            raise ValueError("Expected a slim app and a separate signed editor catalog.")
        verify(content, native=True)
    if native and sys.platform == "linux":
        verify_local_appimage(folder / f"{APP.replace(' ', '-')}-{VERSION}-{host()['target']}.AppImage")
    print(f"Keep {output} beside the app, or choose this folder in Updates.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--native", action="store_true", help="verify the first-run UI and all four installs")
    mode.add_argument("--stage", type=Path, help="prepare a separate installer signing step")
    parser.add_argument("--separate", action="store_true", help="keep the signed editor folder beside the app")
    options = parser.parse_args()
    if options.stage and options.separate:
        parser.error("Use --separate with an installer, or use --stage for a full offline package.")
    DIST.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="offline-", dir=DIST) as directory:
        work = Path(directory)
        if options.separate:
            separate_build(work, options.native)
        else:
            build(work, options.native, options.stage)
