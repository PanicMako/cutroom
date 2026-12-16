"""Public release operations are replaced with loopback or a local bare Git repository."""
from copy import deepcopy
import json
from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest
from unittest.mock import Mock, patch

import channel
import publish
from releases import ARCHIVES, LOCK, TARGETS, filename, host, pins
from tests.test_upstream import Feed, baseline
import weekly


def local_releases(feed):
    for pin in pins().values():
        repo, tag = pin["repo"], pin["tag"]
        base = f"/repos/{repo}"
        stable = {"tag_name": tag, "draft": False, "prerelease": False,
                  "assets": [{"name": filename(pin, targets[0]), "digest": "sha256:" + pin[key]}
                             for key, targets in ARCHIVES.items()]}
        feed.routes[f"{base}/releases?per_page=100&page=1"] = [
            {"tag_name": "v77.0.0", "prerelease": True},
            {"tag_name": "v88.0.0", "draft": True}, {"tag_name": "v90.0.0-rc1"},
            {"tag_name": "stable"}, {"tag_name": "v0.0.1"}, stable]
        feed.routes[f"{base}/releases/tags/{tag}"] = stable
        if f"{base}/git/ref/tags/{tag}" not in feed.routes:
            feed.routes[f"{base}/git/ref/tags/{tag}"] = {
                "object": {"type": "commit", "sha": pin["commit"]}}


def public_matrix(data, revision=None):
    """Construct one complete release without rewriting older rollback entries."""
    lock = tomllib.loads(data.decode())
    rev = lock["bundle_revision"] if revision is None else revision
    catalog = json.loads((LOCK.parent / "index.json").read_bytes())
    source = catalog["modules"]
    catalog["modules"] = []
    for name, pin in lock["modules"].items():
        upstream = {key: pin[key] for key in ("tag", "repo", "commit")}
        m = next(item for item in source if item["id"] == name and item["upstream"] == upstream)
        m["version"] = f'{pin["tag"][1:]}+cutroom.{rev}'
        m["embed_tiers"] = dict.fromkeys(("macos", "windows", "linux"), 3)
        build = m["version"].replace("+", "_")
        m["artifacts"] = {
            t: {"url": f"https://example.org/{name}-{build}-{t}.tar.zst",
                "sha256": "1"*64, "size": 150} for t in TARGETS
        }
        catalog["modules"].append(m)
    return catalog


class WeeklyTests(unittest.TestCase):
    def setUp(self):
        self.temp = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.lock = baseline(self.temp)
        self.old = self.lock.read_bytes()
        self.feed = self.enterContext(Feed())
        local_releases(self.feed)
        self.plan = weekly.resolve(self.feed.api, self.lock)

    def test_pagination_and_release_order_do_not_trust_latest_alias(self):
        path = f"/repos/{self.feed.repo}/releases?per_page=100&page="
        self.feed.routes[path+"1"] = [{"tag_name": "v0.9.99"}] * 100
        self.feed.routes[path+"2"] = [{"tag_name": "v0.10.12"}, {"tag_name": "v0.10.11"}]
        self.assertEqual(weekly.newest(self.feed.api, self.feed.repo), "v0.10.12")
        self.assertFalse(any(call.endswith("/latest") for call in self.feed.calls))
        self.feed.routes[path+"1"] = [{"tag_name": "main"}, {"tag_name": "v0.1.0", "draft": True}]
        with self.assertRaises(ValueError):
            weekly.newest(self.feed.api, self.feed.repo)

    def test_all_six_sources_and_unchanged_tags_are_checked(self):
        self.assertEqual(len(self.plan["changes"]), 6)
        with weekly.proposed(self.plan, self.lock):
            self.assertEqual(pins(self.lock), pins())
        self.assertEqual(self.lock.read_bytes(), self.old)
        pin = pins()["animation"]
        ref = f"/repos/{pin['repo']}/git/ref/tags/{pin['tag']}"
        self.feed.routes[ref]["object"]["sha"] = "8" * 40
        with self.assertRaisesRegex(ValueError, "changed in place"):
            weekly.resolve(self.feed.api, self.lock)
        self.assertEqual(self.lock.read_bytes(), self.old)

    def test_build_restores_lock_on_each_gate_and_packs_only_after_native_checks(self):
        target = host()["target"]
        commands = []

        def run(*argv):
            self.assertEqual(pins(self.lock), pins())
            commands.append(argv)

        weekly.build(self.plan, target, run, self.lock)
        self.assertIn(weekly.CONTRACTS, commands)
        self.assertIn(("just", "single-window-check"), commands)
        self.assertEqual(sum("package-module" in args for args in commands), 6)
        self.assertLess(commands.index(weekly.CONTRACTS), commands.index(("just", "single-window-check")))
        i = commands.index(("just", "single-window-check"))
        self.assertTrue(all("package-module" not in argv for argv in commands[:i]))
        self.assertTrue(all("package-module" in argv for argv in commands[i+1:]))
        self.assertEqual(self.lock.read_bytes(), self.old)
        for stop in range(len(commands)):
            worker = Mock(side_effect=[None] * stop + [RuntimeError("gate")])
            with self.assertRaisesRegex(RuntimeError, "gate"):
                weekly.build(self.plan, target, worker, self.lock)
            self.assertEqual(worker.call_count, stop + 1)
            self.assertEqual(self.lock.read_bytes(), self.old)
        with self.assertRaisesRegex(ValueError, "architecture"):
            weekly.build(self.plan, next(t for t in TARGETS if t != target), run, self.lock)

    def test_proposals_cannot_inject_lock_fields_or_skip_targets(self):
        for tamper in ("field", "duplicate", "missing", "digest", "sha", "older", "base"):
            plan = deepcopy(self.plan)
            changes = plan["changes"]
            pin = changes[0]["new"]
            if tamper == "field":
                pin["extra"] = "arbitrary"
            elif tamper == "duplicate":
                changes[2] = changes[0]
            elif tamper == "missing":
                changes.pop()
            elif tamper == "digest":
                pin.pop("linux_arm64_sha256")
            elif tamper == "sha":
                pin["commit"] = "main"
            elif tamper == "older":
                changes[-1]["new"]["tag"] = "v0.0.0"
            else:
                plan["baseline"] = "1" * 64
            with self.assertRaises(ValueError):
                weekly.materialize(plan, self.lock)
            self.assertEqual(self.old, self.lock.read_bytes())

    def test_no_updates_only_after_a_complete_public_matrix(self):
        data = weekly.materialize(self.plan, self.lock)
        self.assertFalse(weekly.current(data, self.temp))
        feed = self.temp / "public/index.json"
        feed.parent.mkdir()
        catalog = public_matrix(data)
        feed.write_text(json.dumps(catalog))
        self.assertTrue(weekly.current(data, self.temp))
        with patch.object(channel, "previous", return_value="5"*40), \
                patch.object(subprocess, "run") as verify:
            self.assertFalse(weekly.needs_build(data, self.temp))
            self.assertIn("verify_channel", verify.call_args.args[0])
            self.assertTrue(verify.call_args.kwargs["check"])
            self.assertNotIn("GH_TOKEN", verify.call_args.kwargs["env"])
            verify.side_effect = subprocess.CalledProcessError(1, ["verify_channel"])
            with self.assertRaises(subprocess.CalledProcessError):
                weekly.needs_build(data, self.temp)
        with patch.object(channel, "previous", return_value=None):
            self.assertTrue(weekly.needs_build(data, self.temp))
        for field, bad in [("sha256", "invalid"), ("size", 0), ("url", "http://host/file")]:
            altered = deepcopy(catalog)
            altered["modules"][0]["artifacts"]["macos-aarch64"][field] = bad
            feed.write_text(json.dumps(altered))
            self.assertFalse(weekly.current(data, self.temp))
        old = deepcopy(catalog)
        old["modules"][0]["embed_tiers"]["windows"] = 1
        feed.write_text(json.dumps(old))
        self.assertFalse(weekly.current(data, self.temp))
        catalog["modules"][0]["artifacts"].pop("macos-x86_64")
        feed.write_text(json.dumps(catalog))
        self.assertFalse(weekly.current(data, self.temp))

    def test_prior_integration_releases_cannot_duplicate_or_replace_a_current_build(self):
        data = weekly.materialize(self.plan, self.lock)
        feed = self.temp / "public/index.json"
        feed.parent.mkdir()
        current = public_matrix(data)
        previous = public_matrix(data, tomllib.loads(data.decode())["bundle_revision"] - 1)
        self.assertEqual(len(current["modules"]), 6)
        for before in (True, False):
            first, second = (previous, current) if before else (current, previous)
            history = {**current, "modules": first["modules"] + second["modules"]}
            feed.write_text(json.dumps(history))
            self.assertTrue(weekly.current(data, self.temp))
            for item in current["modules"]:
                with self.subTest(older_first=before, editor=item["id"]):
                    duplicate = deepcopy(history)
                    duplicate["modules"].append(item)
                    feed.write_text(json.dumps(duplicate))
                    self.assertFalse(weekly.current(data, self.temp))
                    missing = deepcopy(history)
                    missing["modules"].remove(item)
                    feed.write_text(json.dumps(missing))
                    self.assertFalse(weekly.current(data, self.temp))

    def test_review_or_upload_failure_cannot_promote_the_channel(self):
        for stop in ("push", "upload", "pr", None):
            calls = []

            def operation(name, result=None):
                def act(*args):
                    calls.append(name)
                    if name == stop:
                        raise RuntimeError(name)
                    return result
                return act

            api = Mock()
            api.request.side_effect = operation("pr", {"number": 10})
            with (patch.object(publish, "git", side_effect=operation("push")),
                  patch.object(publish, "upload", side_effect=operation("upload")),
                  patch.object(channel, "git", return_value="5"*40),
                  patch.object(channel, "promote", side_effect=operation("promote"))):
                def ship():
                    weekly.deliver(api, "owner/sample", "main", "234", self.plan,
                                   "editors-test-1", None, [])
                if stop:
                    with self.assertRaisesRegex(RuntimeError, stop):
                        ship()
                    self.assertNotIn("promote", calls)
                else:
                    ship()
                    self.assertEqual(calls, ["push", "upload", "pr", "promote"])
                    endpoint, review = api.request.call_args.args
                    self.assertEqual(endpoint, "/repos/owner/sample/pulls")
                    self.assertEqual(review["base"], "main")
                    self.assertTrue(review["head"].startswith("cutroom/weekly-"))
                    for pin in pins().values():
                        self.assertIn(pin["commit"], review["body"])
        weekly.failure(self.feed.api, "owner/sample", "234", "native")
        issue, = self.feed.issues
        self.assertIn("native", issue["title"])
        self.assertIn("/actions/runs/234/logs", issue["body"])

    def test_workflow_requires_approval_free_native_matrix_before_signing(self):
        workflow = (LOCK.parents[1] / ".github/workflows/upstream-watch.yml").read_text()
        self.assertIn("17 4 * * 1", workflow)
        self.assertIn("workflow_dispatch:", workflow)
        before, publish_job = workflow.split("\n  publish:\n")
        self.assertNotIn("secrets.", before)
        self.assertIn("needs: [scan, native]", publish_job)
        self.assertIn("pull-requests: write", publish_job)
        self.assertIn("if: failure()", publish_job)
        self.assertIn("python3 scripts/weekly.py issue", publish_job)
        table = weekly.matrix('{"windows-aarch64":"native-win-arm"}')["include"]
        self.assertEqual({row["target"] for row in table}, set(TARGETS))
        self.assertEqual([r["runner"] for r in table if r["target"] == "windows-aarch64"], ["native-win-arm"])
        for invalid in ('{"unknown":"linux"}', '{"linux-x86_64":"bad runner/label"}', "[]"):
            with self.assertRaises(ValueError):
                weekly.matrix(invalid)


class ChannelTests(unittest.TestCase):
    def test_feed_urls_require_https_and_no_credentials_or_newlines(self):
        self.assertEqual(channel.address("owner/sample"),
                         "https://raw.githubusercontent.com/owner/sample/cutroom-feed/public/index.json")
        good = "https://updates.example.com/public/index.json"
        self.assertEqual(channel.address("owner/sample", good), good)
        for url in (good.replace("https:", "http:"), good + "?v=1", good + "#secret",
                    good.replace("updates.", "name@updates."), good + "\nOTHER=1"):
            with self.assertRaises(ValueError):
                channel.address("owner/sample", url)

    def test_actual_git_branch_is_catalog_only_and_stale_push_is_atomic(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        origin = root / "origin.git"
        client = root / "checkout"
        client.mkdir()
        def git(*args):
            return channel.git(*args, root=client)
        git("init", "--quiet", "--bare", "--initial-branch=main", str(origin))
        git("init", "--quiet", "--initial-branch=main")
        git("remote", "add", "origin", str(origin))
        git("config", "commit.gpgsign", "false")
        git("config", "core.autocrlf", "false")
        (client / "unrelated.txt").write_text("not public feed data")
        modules = client / "modules"
        (modules / "public").mkdir(parents=True)
        for p in (*publish.INDEX_FILES, "index.toml", *("public/" + n for n in publish.INDEX_FILES)):
            (modules / p).write_bytes(b"old")
        def commit(text):
            (modules / "public/index.json").write_bytes(text.encode())
            git("add", ".")
            git(*channel.BOT, "commit", "-qm", text)
        commit("first")
        self.assertIsNone(channel.previous(root / "absent", root=client))
        channel.promote(None, "First", "main", root=client)
        initial_main = git("rev-parse", "HEAD")
        first = channel.previous(root / "first", root=client)
        self.assertEqual((root / "first/public/index.json").read_bytes(), b"first")
        self.assertNotIn("unrelated", git("ls-tree", first))
        commit("second")
        channel.promote(first, "Second", root=client)
        second = channel.previous(root / "second", root=client)
        self.assertNotEqual(first, second)
        commit("racing")
        with self.assertRaises(subprocess.CalledProcessError):
            channel.promote(first, "Stale", "main", root=client)
        self.assertEqual(git("ls-remote", "origin", "refs/heads/main").split()[0], initial_main)
        self.assertEqual(git("ls-remote", "origin", channel.REF).split()[0], second)
