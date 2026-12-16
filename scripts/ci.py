"""Shared native CI steps. Run through just ci-local on a developer machine."""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile

from releases import DIST, ROOT, TARGETS, host


def run(*cmd, cwd=ROOT, env=None):
    print("+", *cmd, flush=True)
    # Background encoders must not consume the caller's terminal or script.
    subprocess.run(cmd, check=True, cwd=cwd, env=env, stdin=subprocess.DEVNULL)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--local", action="store_true")
    parser.add_argument("--target", choices=TARGETS)
    args = parser.parse_args()
    row = host()
    if args.target is not None and args.target != row["target"]:
        raise ValueError(f"Expected {args.target}, rustc reported {row['triple']}")
    print(f"Native CI on {row['target']} · {row['triple']}", flush=True)
    if args.local:
        run("actionlint")
    tools = DIST / "media-tools/bin"
    if tools.is_dir():
        os.environ["PATH"] = str(tools) + os.pathsep + os.environ["PATH"]
    for tool in ("ffmpeg", "ffprobe", "just"):
        if not shutil.which(tool):
            raise RuntimeError(f"Install {tool} before running the native checks.")
    run(sys.executable, "-m", "unittest", "discover", "-s", "tests", "-v", cwd=ROOT / "scripts")
    run("cargo", "fmt", "--check")
    run("cargo", "clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings")
    run("cargo", "clippy", "-p", "shell", "--all-targets", "--all-features", "--locked", "--", "-D", "warnings")
    run("cargo", "build", "--release", "--workspace", "--locked")
    run(sys.executable, "scripts/fetch-cli.py")
    with tempfile.TemporaryDirectory() as temp:
        # Tests see all six verified headless tools, even if this user disabled
        # or uninstalled a bundled application in their personal profile.
        env = dict(os.environ, CUTROOM_DATA_DIR=temp, CUTROOM_CLI_DIR=str(ROOT / "third_party/bin"),
                   CUTROOM_PYTHON=sys.executable)
        env.pop("CUTROOM_MANAGED_ONLY", None)
        run("just", "fixtures", env=env)
        run("cargo", "test", "--workspace", "--locked", env=env)
        run("cargo", "test", "-p", "shell", "--all-features", "--locked", env=env)
        if row["e2e"]:
            run("just", "e2e", env=env)
    if args.local and shutil.which("act"):
        linux = "linux-" + row["target"].split("-")[1]
        label = TARGETS[linux]["runner"]
        run("act", "push", "--workflows", ".github/workflows/ci.yml", "--job", "native",
            "--matrix", f"target:{linux}", "-P", f"{label}=catthehacker/ubuntu:act-24.04")
    print("Native CI passed.", flush=True)


if __name__ == "__main__":
    main()
