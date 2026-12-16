"""The real release resolver and promotion logic, talking only to loopback."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading
import unittest

import publish
from releases import ARCHIVES, LOCK, filename, module_tag, pins
import upstream


class Feed:
    def __init__(self):
        self.routes = {}
        self.issues = []
        self.calls = []
        for pin in pins().values():
            self.routes[f"/repos/{pin['repo']}/releases/latest"] = {"tag_name": pin["tag"]}
        self.video = pins()["video"]
        self.tag = self.video["tag"]
        self.repo = self.video["repo"]
        self.ref = f"/repos/{self.repo}/git/ref/tags/{self.tag}"
        self.asset = f"/repos/{self.repo}/releases/tags/{self.tag}"
        self.routes[self.ref] = {"object": {"type": "tag", "sha": "a" * 40}}
        self.routes[f"/repos/{self.repo}/git/tags/" + "a" * 40] = {
            "object": {"type": "commit", "sha": self.video["commit"]}}
        self.routes[self.asset] = {
            "tag_name": self.tag, "draft": False, "prerelease": False,
            "assets": [{"name": filename(self.video, targets[0]),
                        "digest": "sha256:" + self.video[key]} for key, targets in ARCHIVES.items()]
        }

    def __enter__(self):
        feed = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                feed.calls.append(self.path)
                if self.path not in feed.routes:
                    self.send_error(404)
                    return
                self.reply(200, feed.routes[self.path])

            def do_POST(self):
                if self.path != "/repos/owner/sample/issues":
                    self.send_error(404)
                    return
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                feed.issues.append(body)
                self.reply(201, {"number": len(feed.issues)})

            def reply(self, code, body):
                payload = json.dumps(body).encode()
                self.send_response(code)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=lambda: self.server.serve_forever(0.02))
        self.thread.start()
        self.api = upstream.GitHub(f"http://127.0.0.1:{self.server.server_port}")
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.thread.join()
        self.server.server_close()


def baseline(folder):
    lock = folder / "index.toml"
    lock.write_text(LOCK.read_text().replace(pins()["video"]["tag"], "v0.0.0", 1))
    return lock


class WatcherTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.lock = baseline(self.dir)
        self.initial = self.lock.read_bytes()
        self.feed = self.enterContext(Feed())
        self.api = self.feed.api
        self.tag = self.feed.tag

    def exercise(self, fail=None):
        updates = upstream.discover(self.api, self.lock)
        self.assertEqual(updates, [{"module": "video", "upstream_tag": self.tag}])
        change = upstream.candidate(self.api, "video", self.tag, self.lock)
        self.assertEqual(change["new"], self.feed.video)
        self.assertIn(f"/repos/{self.feed.repo}/git/tags/" + "a" * 40, self.feed.calls)
        src = self.dir / "source"
        src.mkdir()
        (src / "entry").write_text("unexpected\n" if fail == "patch" else "open\n", newline="\n")
        patch = self.dir / "embed.patch"
        patch.write_text("diff --git a/entry b/entry\n--- a/entry\n+++ b/entry\n@@ -1 +1,2 @@\n open\n+embed\n",
                         newline="\n")
        steps = []
        next_dir = self.dir / "staged"
        proposal = self.dir / "candidate.json"
        proposal.write_text(json.dumps(change))

        # Use a tiny source tree to exercise git apply on every target without
        # compiling a different upstream release in a unit test. Also assert
        # the exact full, unfiltered command executed by the six build jobs.
        def worker(*argv):
            self.assertEqual(pins(self.lock)["video"], self.feed.video)
            env = dict(os.environ, GIT_CEILING_DIRECTORIES=str(self.dir))
            if "scripts/build-desktop.py" in argv:
                checking = "--check" in argv
                steps.append("patch check" if checking else "apply")
                subprocess.run(["git", "apply", "--no-index",
                                *(["--check"] if checking else []), patch],
                               cwd=src, check=True, env=env, stderr=subprocess.PIPE)
            elif argv[:2] == ("cargo", "test"):
                self.assertEqual(argv, ("cargo", "test", "--locked", "-p", "craft-adapter",
                                        "--", "--include-ignored"))
                steps.append("contracts")
                if fail == "contracts" or (src / "entry").read_text() != "open\nembed\n":
                    raise subprocess.CalledProcessError(1, argv)
            elif "package-module" in argv:
                self.assertEqual(steps[-1], "contracts")
                steps.append("archive")
            else:
                self.assertIn(argv[1], {"scripts/fetch-cli.py", "scripts/fetch-sources.py"})

        try:
            upstream.build(change, worker, self.lock)
            self.assertEqual(steps, ["patch check", "apply", "contracts", "archive"])
            self.assertEqual(self.lock.read_bytes(), self.initial)
            validated = publish.prepare(self.api, "video", self.tag, self.lock, proposal)
            # The Rust release tests separately generate and verify the actual
            # detached signatures. Here we test the atomic Git publication boundary.
            for d in (next_dir, next_dir / "public"):
                d.mkdir()
                for name in publish.INDEX_FILES:
                    (d / name).write_bytes(b"publisher output")
                (d / "index.json").write_text(json.dumps({"modules": [{"upstream": change["new"]}]}))
            with publish.promotion(validated, next_dir, self.lock) as files:
                self.assertEqual(len(files), 7)
                self.assertEqual(pins(self.lock)["video"], self.feed.video)
                if fail == "upload":
                    raise subprocess.CalledProcessError(1, ["upload"])
        except subprocess.CalledProcessError:
            upstream.report_failure(self.api, "owner/sample", 1234, "video", self.tag)
            if not fail:
                raise
        return steps

    def test_new_stable_tag_patch_contract_then_update_index(self):
        self.exercise()
        self.assertFalse(self.feed.issues)
        self.assertEqual(pins(self.lock), pins())
        for name in ["index.json", "public/index.json"]:
            entry, = json.loads((self.dir / name).read_text())["modules"]
            self.assertEqual(entry["upstream"], self.feed.video)
        self.assertEqual(upstream.discover(self.api, self.lock), [])

    def test_rebuilding_one_upstream_tag_never_reuses_the_previous_release_url(self):
        for revision in (1, 2, 10):
            self.lock.write_text(re.sub(r"(?m)^bundle_revision = \d+$",
                                        f"bundle_revision = {revision}", LOCK.read_text()))
            self.assertEqual(module_tag("video", self.tag, self.lock),
                             f"module-video-{self.tag}-cutroom.{revision}")
        for invalid in ("0", "-1", "true", "4294967296"):
            self.lock.write_text(re.sub(r"(?m)^bundle_revision = \d+$",
                                        f"bundle_revision = {invalid}", LOCK.read_text()))
            with self.assertRaises(ValueError):
                module_tag("video", self.tag, self.lock)

    def assert_reported(self):
        self.assertEqual(self.lock.read_bytes(), self.initial)
        self.assertFalse((self.dir / "index.json").exists())
        self.assertFalse((self.dir / "public/index.json").exists())
        issue, = self.feed.issues
        self.assertIn("video " + self.tag, issue["title"])
        self.assertIn("https://github.com/owner/sample/actions/runs/1234", issue["body"])

    def test_patch_failure_opens_issue_without_running_contracts(self):
        self.assertEqual(self.exercise("patch"), ["patch check"])
        self.assert_reported()

    def test_contract_failure_stops_before_package_and_opens_issue(self):
        self.assertEqual(self.exercise("contracts"), ["patch check", "apply", "contracts"])
        self.assert_reported()

    def test_failed_upload_rolls_back_both_catalogs_and_pin(self):
        self.assertEqual(self.exercise("upload")[-1], "archive")
        self.assert_reported()

    def test_annotated_or_lightweight_tags_but_no_moved_tag(self):
        self.feed.routes[self.feed.ref]["object"] = {"type": "commit", "sha": self.feed.video["commit"]}
        self.assertEqual(upstream.candidate(self.api, "video", self.tag, LOCK)["new"], self.feed.video)
        self.feed.routes[self.feed.ref]["object"]["sha"] = "b" * 40
        with self.assertRaisesRegex(ValueError, "changed in place"):
            upstream.candidate(self.api, "video", self.tag, LOCK)

    def test_prereleases_older_versions_and_same_tags_do_not_trigger_work(self):
        endpoint = f"/repos/{self.feed.repo}/releases/latest"
        for item in [{"tag_name": "v9.0.0", "prerelease": True}, {"tag_name": "v1.0.0", "draft": True},
                     {"tag_name": "v0.0.0"}, {"tag_name": self.tag}]:
            self.feed.routes[endpoint] = item
            self.assertFalse(upstream.discover(self.api, LOCK))
        self.assertGreater(upstream.version("v0.10.0"), upstream.version("v0.9.9"))

    def test_invalid_tag_missing_architecture_and_stale_work_are_rejected(self):
        for tag in ["main", "v1.2.3-rc1", "v1.0.0\nkey=abc", "../v1.0.0", "v01.0.0", "v0.0.0"]:
            with self.assertRaises(ValueError):
                upstream.candidate(self.api, "video", tag, LOCK)
        valid = upstream.candidate(self.api, "video", self.tag, self.lock)
        with self.assertRaisesRegex(ValueError, "changed during"):
            upstream.replacement(valid, LOCK)
        self.feed.routes[self.feed.asset]["assets"].pop()
        with self.assertRaisesRegex(ValueError, "digest"):
            upstream.candidate(self.api, "video", self.tag, self.lock)
        self.assertEqual(self.lock.read_bytes(), self.initial)
