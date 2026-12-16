"""Install just the pinned headless tools, on each supported native target."""
import argparse
import concurrent.futures
from contextlib import contextmanager
from pathlib import Path, PurePosixPath, PureWindowsPath
import shutil
import stat
import subprocess
import tarfile
import tempfile
import zipfile

from releases import ARCHIVES, BIN, CACHE, filename, host, pins, sha256


@contextmanager
def member(archive, executable):
    """Stream one ordinary file to a name we choose. Never extract archive paths."""
    def wanted(name):
        path = PurePosixPath(name.replace("\\", "/"))
        if path.name != executable:
            return False
        if path.is_absolute() or ".." in path.parts or PureWindowsPath(name).drive:
            raise ValueError("Unexpected path for the released CLI")
        return True

    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as files:
            item, = [e for e in files.infolist() if wanted(e.filename) and not e.is_dir()]
            if stat.S_IFMT(item.external_attr >> 16) not in (0, stat.S_IFREG):
                raise ValueError("The released CLI must be an ordinary file")
            with files.open(item) as stream:
                yield stream
    else:
        with tarfile.open(archive, "r:gz") as files:
            # Linux tarballs can have a bash completion with the *same*
            # basename under share/. Only accept a single binary under bin/.
            item, = [e for e in files if wanted(e.name) and PurePosixPath(e.name).parent.name == "bin"]
            if not item.isfile() or not item.mode & 0o111:
                raise ValueError("The released CLI must be an ordinary executable")
            with files.extractfile(item) as stream:
                yield stream


def fetch(pin, target, cache=CACHE, dest=BIN):
    name = pin["repo"].split("/")[-1] + "-cli"
    if target.startswith("windows-"):
        name += ".exe"
    asset = filename(pin, target)
    checksum = next(pin[k] for k, targets in ARCHIVES.items() if target in targets)
    cache.mkdir(exist_ok=True, parents=True)
    dest.mkdir(exist_ok=True, parents=True)
    archive = cache / asset
    if not archive.exists():
        url = "https://github.com/{repo}/releases/download/{tag}/".format(**pin) + asset
        with tempfile.TemporaryDirectory(dir=cache) as temp:
            partial = Path(temp) / asset
            subprocess.run(["curl", "-fsSL", "--proto", "=https", "--retry", "3",
                            url, "-o", partial], check=True)
            if sha256(partial) != checksum:
                raise ValueError(f"Invalid digest for {asset}. Check the release lock.")
            partial.replace(archive)
    elif sha256(archive) != checksum:
        raise ValueError(f"The cached {asset} failed verification. Clear this download and retry.")
    with tempfile.TemporaryDirectory(dir=dest) as temp:
        output = Path(temp) / name
        with member(archive, name) as src, output.open("xb") as dst:
            shutil.copyfileobj(src, dst)
        if output.stat().st_size == 0:
            raise ValueError(f"Empty executable in {asset}")
        output.chmod(0o755)
        output.replace(dest / name)
    print(name, pin["tag"], target, "verified", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("modules", nargs="*", help="module ids (default all)")
    args = parser.parse_args()
    modules = pins()
    target = host()["target"]
    with concurrent.futures.ThreadPoolExecutor(3) as workers:
        futures = [workers.submit(fetch, modules[key], target) for key in args.modules or modules]
        for future in futures:
            future.result()


if __name__ == "__main__":
    main()
