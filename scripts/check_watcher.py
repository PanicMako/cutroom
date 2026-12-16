"""Host integration of the loopback watcher using the real locked Video release."""
from pathlib import Path
import json
import subprocess
import tempfile

from releases import ROOT, pins
from tests.test_upstream import Feed, baseline
import publish
import upstream


def check():
    folder = ROOT / "out/watcher"
    folder.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder) as scratch, Feed() as feed:
        tmp = Path(scratch)
        lock = baseline(tmp)
        old = lock.read_bytes()
        update, = upstream.discover(feed.api, lock)
        change = upstream.candidate(feed.api, update["module"], update["upstream_tag"], lock)
        if change["new"] != pins()["video"]:
            raise ValueError("The loopback candidate should be the actual locked checkout")
        proposal = tmp / "proposal.json"
        proposal.write_text(json.dumps(change))
        assets = tmp / "assets"
        # No substitutions for patch, release build, CLI verification or tests.
        upstream.build(change, lock=lock, output=assets)
        if lock.read_bytes() != old:
            raise ValueError("Native builds must leave the baseline intact")
        next_index = tmp / "candidate"
        subprocess.run(["cargo", "xtask", "check-candidate", "video", assets, next_index],
                       check=True, cwd=ROOT)
        checked = publish.prepare(feed.api, "video", feed.tag, lock, proposal)
        with publish.promotion(checked, next_index, lock):
            catalog = json.loads((tmp / "public/index.json").read_text())
            item, = catalog["modules"]
            if (item["upstream"]["commit"] != change["new"]["commit"] or
                    item["upstream"]["tag"] != feed.tag or pins(lock) != pins() or
                    feed.issues or upstream.discover(feed.api, lock)):
                raise ValueError("The simulated publisher did not advance exactly one release")
        print("Watcher · advanced an isolated index to the pinned Video release and verified the next scan is empty.")


if __name__ == "__main__":
    check()
