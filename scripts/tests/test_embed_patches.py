"""Keep the selected dependency patch tied to the release being built."""
import importlib
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

desktop = importlib.import_module("build-desktop")


class EmbedPatches(unittest.TestCase):
    def test_release_binary_requires_pane_and_version_configuration(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "test-editor"
            markers = (b"CUTROOM_SURFACE", b"CRAFT_VERSIONS_FILE")
            for index, marker in enumerate(markers):
                binary.write_bytes(b"\x00" + marker)
                with self.assertRaisesRegex(ValueError, markers[1 - index].decode()):
                    desktop.check_launcher(binary)
            binary.write_bytes(b"\x00".join(markers))
            desktop.check_launcher(binary)

    def test_use_the_release_lock_without_switching_the_active_pin(self):
        self.assertEqual([p.name for p in desktop.patches("filmcraft", desktop.PINS["video"])],
                         ["embed.patch"])
        anchors = desktop.LOCKS["vectorcraft"]
        for tag in ("v0.25.3", "v0.26.0"):
            pin = {"tag": tag, "commit": anchors[tag]}
            code, lock = desktop.patches("vectorcraft", pin)
            self.assertEqual(code.name, "embed.patch")
            self.assertEqual(lock.name, f"lock-{tag}.patch")
            self.assertNotIn("Cargo.lock", code.read_text())
            self.assertEqual([line for line in lock.read_text().splitlines() if line.startswith("diff --git ")],
                             ["diff --git a/Cargo.lock b/Cargo.lock"])
            with self.assertRaisesRegex(ValueError, "commit"):
                desktop.patches("vectorcraft", dict(pin, commit="e" * 40))
        latest = desktop.patches("vectorcraft", {"tag": "v0.26.1", "commit": "d" * 40})
        self.assertEqual(latest[1].name, "lock-v0.26.0.patch")
        with self.assertRaisesRegex(ValueError, "dependency patch"):
            desktop.patches("vectorcraft", {"tag": "v0.25.2", "commit": "f" * 40})

    def test_budget_is_shared_and_a_broken_second_patch_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp)
            subprocess.run(["git", "init", "-q", source], check=True)
            patches = []
            for name, count in [("first", 150), ("second", 151)]:
                (source / name).write_text("original\n")
                path = source / f"{name}.patch"
                path.write_text(f"--- a/{name}\n+++ b/{name}\n@@ -1 +1,{count + 1} @@\n original\n"
                                + "+added\n" * count, newline="\n")
                patches.append(path)
            self.assertEqual(desktop.check_patches(source, patches[:1]), 150)
            with self.assertRaisesRegex(ValueError, "budget"):
                desktop.check_patches(source, patches)
            (source / "second").write_text("moved\n")
            with self.assertRaisesRegex(subprocess.CalledProcessError, "git.*apply"):
                desktop.check_patches(source, patches)
            self.assertEqual((source / "first").read_text(), "original\n")

    def test_lock_edit_rebuilds_the_archive_and_leaves_the_checkout_untouched(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            source = root / "third_party/example"
            source.mkdir(parents=True)
            original = {"source": "before", "Cargo.lock": "upstream"}
            for file, content in original.items():
                (source / file).write_text(content + "\n", newline="\n")

            def git(*args):
                return subprocess.check_output(["git", "-C", source, *args], text=True).strip()

            git("init", "-q")
            git("config", "core.autocrlf", "false")
            git("add", ".")
            git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                "commit", "-qm", "fixture", "--no-gpg-sign")
            git("-c", "tag.gpgsign=false", "tag", "v1.0.0")
            sha = git("rev-parse", "HEAD")
            pin = {"tag": "v1.0.0", "commit": sha, "repo": "example/example"}
            directory = root / "patches/example"
            directory.mkdir(parents=True)

            def change(file, name, content):
                (directory / name).write_text(
                    f"--- a/{file}\n+++ b/{file}\n@@ -1 +1 @@\n-{original[file]}\n+{content}\n",
                    newline="\n")

            change("source", "embed.patch", "embedded")
            run = subprocess.run
            built = []

            def build(cmd, **options):
                if cmd[0] != "cargo":
                    return run(cmd, **options)
                self.assertIn("--locked", cmd)
                archive = options["cwd"]
                self.assertEqual((archive / "source").read_text(), "embedded\n")
                built.append((archive, (archive / "Cargo.lock").read_text()))
                binary = root / "target/craft-desktop/release/example"
                binary.parent.mkdir(parents=True, exist_ok=True)
                binary.with_suffix(".exe" if desktop.os.name == "nt" else "").write_bytes(
                    b"CUTROOM_SURFACE\x00CRAFT_VERSIONS_FILE")

            with (mock.patch.object(desktop, "ROOT", root),
                  mock.patch.object(desktop, "TARGET", root / "target"),
                  mock.patch.object(desktop, "LOCKS", {"example": {"v1.0.0": sha}}),
                  mock.patch.object(subprocess, "run", side_effect=build)):
                for value in ("first", "first", "second"):
                    change("Cargo.lock", "lock-v1.0.0.patch", value)
                    desktop.prepare(pin, check_only=False)
            self.assertEqual(built[0], built[1])
            self.assertNotEqual(built[0][0], built[2][0])
            self.assertEqual([b[1] for b in built], ["first\n", "first\n", "second\n"])
            self.assertEqual(git("status", "--porcelain"), "")
