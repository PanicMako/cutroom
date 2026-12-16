"""Exercise the native weekly release gates against the six pinned checkouts."""
import json
import os
from pathlib import Path
import tempfile

from releases import LOCK, ROOT, host, pins, sha256
from tests.test_upstream import Feed, baseline
from tests.test_weekly import local_releases
import weekly


def check():
    parent = ROOT / "out/watcher"
    parent.mkdir(parents=True, exist_ok=True)
    target = host()["target"]
    original = LOCK.read_bytes()
    with tempfile.TemporaryDirectory(dir=parent) as folder, Feed() as feed:
        scratch = Path(folder)
        local_releases(feed)
        lock = baseline(scratch)
        baseline_data = lock.read_bytes()
        plan = weekly.resolve(feed.api, lock)
        if weekly.materialize(plan, lock) != original:
            raise ValueError("The proposal must reproduce the actual pinned build byte for byte")
        assets = scratch / "candidates"
        os.environ.update(CUTROOM_DATA_DIR=str(scratch / "profile"),
                          CUTROOM_CLI_DIR=str(ROOT / "third_party/bin"))
        os.environ.pop("CUTROOM_MANAGED_ONLY", None)
        weekly.build(plan, target, lock=lock, assets=assets, clean=True)
        if lock.read_bytes() != baseline_data or LOCK.read_bytes() != original:
            raise ValueError("A build changed its baseline")
        if len(list(assets.glob("*.tar.zst"))) != len(pins()) or feed.issues:
            raise ValueError("An editor archive is missing or the rehearsal opened an issue")
        for name, pin in pins().items():
            metadata = json.loads((assets / f"{name}-{target}.json").read_bytes())
            file = metadata["artifacts"][target]
            archive = assets / file["url"]
            if (metadata["upstream"]["commit"] != pin["commit"]
                    or metadata["embed_tiers"][target.split("-")[0]] != 3
                    or archive.stat().st_size != file["size"] or sha256(archive) != file["sha256"]):
                raise ValueError(f"Invalid build for {name}")
            with tempfile.TemporaryDirectory(dir=scratch) as candidate:
                weekly.execute("cargo", "xtask", "check-candidate", name, assets, candidate)
    print(f"Weekly rehearsal passed on {target}. Six signed local installations passed. No publication.")


if __name__ == "__main__":
    check()
