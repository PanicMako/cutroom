"""Provision the pinned macOS CLI distributions for adapter contracts."""
import concurrent.futures
import hashlib
import pathlib
import shutil
import subprocess
import sys
import tomllib
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
CACHE = ROOT / "third_party" / "downloads"
BIN = ROOT / "third_party" / "bin"

def fetch(pin):
    name = pin["repo"].split("/")[-1] + "-cli"
    filename = name + "-" + pin["tag"][1:] + "-macos-universal.zip"
    archive = CACHE / filename
    url = "https://github.com/{repo}/releases/download/{tag}/".format(**pin) + filename
    if not archive.exists():
        subprocess.run(["curl", "-fsSL", "--retry", "3", url, "-o", archive], check=True)
    with archive.open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != pin["macos_cli_sha256"]:
            archive.unlink()
            raise ValueError(f"Invalid checksum for {filename}. Retry the download.")
    with zipfile.ZipFile(archive) as z:
        [item] = [f for f in z.namelist() if pathlib.PurePosixPath(f).name == name]
        target = BIN / name
        with z.open(item) as src, target.with_suffix(".new").open("wb") as dst:
            shutil.copyfileobj(src, dst)
        target.with_suffix(".new").chmod(0o755)
        target.with_suffix(".new").replace(target)
        print(name, pin["tag"], "verified", flush=True)

if __name__ == "__main__":
    if sys.platform != "darwin":
        sys.exit("Build the CLI binaries from pinned sources on this platform.")
    BIN.mkdir(exist_ok=True, parents=True)
    CACHE.mkdir(exist_ok=True, parents=True)
    with (ROOT / "modules/index.toml").open("rb") as source:
        modules = tomllib.load(source)["modules"]
    with concurrent.futures.ThreadPoolExecutor(3) as workers:
        list(workers.map(fetch, modules.values()))
