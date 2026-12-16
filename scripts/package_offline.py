"""Create a self-contained local build from the six pinned native editors."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from releases import CARGO, DIST, ROOT

PUBLISHER_ENV = frozenset({
    "INDEX_SIGNING_KEY", "CUTROOM_INDEX_URL", "CUTROOM_INDEX_PUBLIC_KEY",
    "APPLE_CERTIFICATE", "APPLE_CERTIFICATE_PASSWORD", "APPLE_ID", "APPLE_TEAM_ID",
    "APPLE_PASSWORD", "WINDOWS_CERTIFICATE", "WINDOWS_CERTIFICATE_PASSWORD",
    "GH_TOKEN", "GITHUB_TOKEN",
})


def build(snapshot, native, stage=None):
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
        args = [sys.executable, "scripts/package.py", "--offline-catalog", snapshot]
        if native:
            args.append("--native")
    subprocess.run(args, cwd=ROOT, env=release_env, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--native", action="store_true", help="verify the first-run UI and all four installs")
    mode.add_argument("--stage", type=Path, help="prepare a separate installer signing step")
    options = parser.parse_args()
    DIST.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="offline-", dir=DIST) as directory:
        build(Path(directory), options.native, options.stage)
