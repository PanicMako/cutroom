"""The public channel is a fast-forward history of signed catalog trees only."""
from pathlib import Path
import os
import re
import subprocess
from urllib.parse import urlparse

from releases import ROOT

BRANCH = "cutroom-feed"
REF = "refs/heads/" + BRANCH
BOT = ["-c", "user.name=github-actions[bot]",
       "-c", "user.email=41898282+github-actions[bot]@users.noreply.github.com"]


def git(*args, root=ROOT):
    return subprocess.check_output(["git", *args], cwd=root).decode().strip()


def previous(folder, root=ROOT):
    """Read metadata only. Never check out or execute the contents of this ref."""
    listing = git("ls-remote", "--heads", "origin", REF, root=root)
    if not listing:
        return None
    sha, ref = listing.split()
    if not re.fullmatch("[0-9a-f]{40}", sha) or ref != REF:
        raise ValueError("Unexpected channel head")
    git("fetch", "--no-tags", "--depth=1", "origin", REF, root=root)
    if git("rev-parse", "FETCH_HEAD", root=root) != sha:
        raise ValueError("The channel advanced. Retry against the new catalog.")
    folder.mkdir(parents=True, exist_ok=False)
    for name in ("index.toml", "index.pub", "index.json", "index.json.minisig",
                 "public/index.json", "public/index.json.minisig", "public/index.pub"):
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        data = subprocess.check_output(["git", "show", sha + ":" + name], cwd=root)
        if not data or len(data) > 8 * 1024 * 1024:
            raise ValueError("Invalid previous catalog")
        path.write_bytes(data)
    return sha


def promote(parent, title, default=None, root=ROOT):
    """No force push. A competing publisher or rejected ref leaves both refs alone."""
    tree = git("rev-parse", "HEAD:modules", root=root)
    parents = ["-p", parent] if parent else []
    head = git(*BOT, "commit-tree", tree, *parents, "-m", title, root=root)
    refs = [f"{head}:{REF}"]
    if default:
        if default == BRANCH:
            raise ValueError("Use a separate default branch for source")
        git("check-ref-format", "--branch", default, root=root)
        refs.append(f"HEAD:refs/heads/{default}")
    git("push", "--atomic", "origin", *refs, root=root)


def address(repo, override=""):
    url = override or f"https://raw.githubusercontent.com/{repo}/{BRANCH}/public/index.json"
    parts = urlparse(url)
    if (not url.isascii() or any(ord(c) < 33 or ord(c) == 127 for c in url)
            or parts.scheme != "https" or not parts.hostname or parts.username is not None
            or parts.password is not None or parts.query or parts.fragment
            or not parts.path.endswith("/index.json")):
        raise ValueError("Choose a public HTTPS index.json URL without credentials or query strings.")
    return url


if __name__ == "__main__":
    key = os.environ["PUBLIC_KEY"]
    if not re.fullmatch("[A-Za-z0-9+/]{56}", key):
        raise ValueError("Set the single-line minisign public key")
    url = address(os.environ["GITHUB_REPOSITORY"], os.getenv("FEED_URL", ""))
    with Path(os.environ["GITHUB_ENV"]).open("a", encoding="utf-8") as output:
        print("CUTROOM_INDEX_PUBLIC_KEY=" + key, "CUTROOM_INDEX_URL=" + url, sep="\n", file=output)
