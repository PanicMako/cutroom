"""Exercise release layouts and integrity checks without certificates or a remote repository."""
import importlib
import io
import json
import os
from pathlib import Path
import stat
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import xml.etree.ElementTree as ET
import zipfile

import downloads
import package
import package_linux
import package_offline
import publish
from releases import APP, ARCHIVES, MATRIX, TARGETS, VERSION, desktop_matrix, filename, pins, sha256
import signing
import verify_package
from verify_package import clean_env, verify_fallback_covers
import windows_llvm

fetch_cli = importlib.import_module("fetch-cli")
desktop = importlib.import_module("build-desktop")


class DistributionTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="studio build ")
        self.addCleanup(tmp.cleanup)
        self.stage = Path(tmp.name)

    def test_base_package_requires_distinct_decodable_covers_and_registered_originals(self):
        covers = [f"renders/final/thumbnail-{i}.png" for i in range(1, 4)]
        originals = [f"craft/photo/cover-{i}.png" for i in range(1, 4)]
        assets = self.stage / "assets.json"
        rows = [dict(path=name, source="Demo", license="CC0") for name in covers + originals]
        for row in rows:
            path = self.stage / row["path"]
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"\x89PNG\r\n\x1a\n" + path.name.encode())

        def probe(tool, *args, capture):
            self.assertEqual(tool, "ffprobe")
            self.assertTrue(capture)
            self.assertIn("-count_frames", args)
            size = (1920, 1080) if args[-1].parent.name == "photo" else (1280, 720)
            track = dict(codec_name="png", width=size[0], height=size[1], nb_read_frames="1")
            return json.dumps({"streams": [dict(track, **override)]})

        override = {}
        assets.write_text(json.dumps(rows))
        verify_fallback_covers(self.stage, covers, probe)
        with self.assertRaisesRegex(ValueError, "numbered"):
            verify_fallback_covers(self.stage, covers[:2] + [covers[0]], probe)
        for key in ("source", "license"):
            for row in rows:
                assets.write_text(json.dumps([dict(item, **{key: " "}) if item == row else item for item in rows]))
                with self.assertRaisesRegex(ValueError, "source or license"):
                    verify_fallback_covers(self.stage, covers, probe)
        assets.write_text(json.dumps(rows))
        for override in [{"width": 720}, {"height": 1280}, {"nb_read_frames": "0"}, {"codec_name": "mjpeg"}]:
            with self.assertRaisesRegex(ValueError, "Invalid demo"):
                verify_fallback_covers(self.stage, covers, probe)
        override = {}
        for paths in [covers, originals]:
            last = self.stage / paths[-1]
            before = last.read_bytes()
            last.write_bytes((self.stage / paths[0]).read_bytes())
            with self.assertRaisesRegex(ValueError, "Duplicate"):
                verify_fallback_covers(self.stage, covers, probe)
            last.write_bytes(b"truncated")
            with self.assertRaisesRegex(ValueError, "not a PNG"):
                verify_fallback_covers(self.stage, covers, probe)
            last.write_bytes(before)

    def test_manual_desktop_build_always_has_all_editors_and_never_requires_a_publisher(self):
        for requested in [*TARGETS, "all"]:
            for key in ("", "configured"):
                matrix = desktop_matrix("workflow_dispatch", "refs/heads/feature", requested, key)
                self.assertTrue(matrix["offline"])
                rows = MATRIX if requested == "all" else [TARGETS[requested]]
                self.assertEqual(matrix["targets"]["include"], rows)
                extras = matrix["extras"]["include"]
                self.assertEqual(len(extras), 2 * len(rows))
                for row in rows:
                    self.assertCountEqual(
                        [item[field] for item in extras if item["target"] == row["target"]
                         for field in ("first", "second")], ["photo", "sound", "vector", "animation"])
        with self.assertRaises(ValueError):
            desktop_matrix("workflow_dispatch", "refs/heads/main", "unknown", "")

    def test_configured_publication_can_ship_two_editors_and_offer_the_others(self):
        def package_mode(key, choice):
            return desktop_matrix("workflow_dispatch", "refs/heads/main", "all", key, choice)["offline"]
        self.assertFalse(package_mode("configured", "automatic"))
        self.assertFalse(package_mode("configured", "online"))
        self.assertTrue(package_mode("", "automatic"))
        self.assertTrue(package_mode("configured", "offline"))
        with self.assertRaises(ValueError):
            package_mode("", "online")
        with self.assertRaises(ValueError):
            package_mode("configured", "unsupported")
        target = "macos-aarch64"
        (self.stage / downloads.filenames(target)[0]).write_bytes(b"installer")
        downloads.manual_build(self.stage, target, "1"*40, online=True)
        self.assertIn("signed feed", (self.stage / "Read me.txt").read_text(encoding="utf-8"))
        summary = downloads.summary(target, "1"*40, "https://example.org/installer", online=True)
        self.assertIn("Video and Motion", summary)
        self.assertNotIn("six editors available offline", summary)

    def test_tagged_release_requires_every_target_and_exact_version(self):
        tag = f"refs/tags/shell-v{VERSION}"
        for key in ("", "configured"):
            result = desktop_matrix("push", tag, "", key)
            self.assertEqual(result["targets"]["include"], MATRIX)
            self.assertEqual(result["offline"], not key)
        for event, ref, target in [
                ("push", tag, "linux-aarch64"), ("push", tag + "0", ""),
                ("push", tag.replace("/tags/", "/heads/"), ""), ("pull_request", tag, "")]:
            with self.assertRaises(ValueError):
                desktop_matrix(event, ref, target, "")

    def test_manual_downloads_show_the_uploaded_build_and_include_installation_and_checksums(self):
        self.assertCountEqual(downloads.LABELS, TARGETS)
        commit = "b0" * 20
        for i, target in enumerate(TARGETS):
            with self.subTest(target=target):
                folder = self.stage / target
                folder.mkdir()
                files = [p for p in publish.installers(folder) if target in p.name]
                formats = {"macos": [".dmg"], "windows": [".exe", ".msi"],
                           "linux": [".AppImage", ".deb", ".flatpak", ".json"]}
                self.assertEqual([f.suffix for f in files], formats[target.split("-")[0]])
                for f in files:
                    f.write_bytes(f.name.encode())
                downloads.manual_build(folder, target, commit)
                guide = (folder / "Read me.txt").read_text(encoding="utf-8")
                self.assertIn(commit, guide)
                self.assertIn("Try demo", guide)
                self.assertIn(downloads.LABELS[target], guide)
                checksums = (folder / "SHA256SUMS").read_bytes()
                self.assertEqual(checksums, "".join(f"{sha256(p)}  {p.name}\n" for p in files).encode())
                url = f"https://github.com/owner/sample/actions/runs/123/artifacts/{i}"
                result = downloads.summary(target, commit, url)
                self.assertIn(f"Download {APP} for {downloads.LABELS[target]}]({url})", result)
                self.assertIn(commit[:12], result)
                self.assertIn(downloads.guidance(target), result)

    def test_manual_downloads_reject_missing_empty_mixed_or_unidentified_builds(self):
        os_id = "macos-aarch64"
        pkg = self.stage / downloads.filenames(os_id)[0]
        for data, extra, commit in [(None, False, "f"*40), (b"", False, "f"*40),
                                    (b"dmg", False, "lost"), (b"dmg", True, "f"*40)]:
            if data is not None:
                pkg.write_bytes(data)
            if extra:
                (self.stage / "old.dmg").write_bytes(b"wrong build")
            with self.assertRaises(ValueError):
                downloads.manual_build(self.stage, os_id, commit)
            self.assertFalse((self.stage / "SHA256SUMS").exists())
        for url in ["", "file:///tmp/app.zip", "https://example.org/a)\n# broken"]:
            with self.assertRaises(ValueError):
                downloads.summary(os_id, "f" * 40, url)

    def test_desktop_release_links_only_the_installable_files_for_each_computer(self):
        tag = f"shell-v{VERSION}"
        files = publish.installers(self.stage)
        notes = downloads.release_notes("owner/sample", tag, files)
        for file in files:
            url = f"https://github.com/owner/sample/releases/download/{tag}/{file.name}"
            self.assertEqual(notes.count(url), int(file.suffix != ".json"))
        self.assertEqual(notes.count("[AppImage]"), 2)
        self.assertEqual(notes.count("[exe]"), 2)
        self.assertEqual(notes.count("[msi]"), 2)
        self.assertEqual(notes.count("[dmg]"), 2)
        with self.assertRaises(ValueError):
            downloads.release_notes("owner/sample", tag, files[1:])

    def test_windows_bindgen_skips_incompatible_llvm_installations(self):
        broken, x64, arm64 = (self.stage / name for name in ("broken", "LLVM 20", "LLVM 22"))
        for directory, machine in [(broken, b""), (x64, b"\x64\x86"), (arm64, b"\x64\xaa")]:
            directory.mkdir()
            header = b"MZ".ljust(60, b"\0") + (64).to_bytes(4, "little")
            (directory / "libclang.dll").write_bytes(header + b"PE\0\0" + machine)
        for target, expected in [("windows-x86_64", x64), ("windows-aarch64", arm64)]:
            for paths in [[broken, x64, arm64], [broken, arm64, x64]]:
                self.assertEqual(windows_llvm.find_llvm(target, paths), expected)
                with self.assertRaisesRegex(RuntimeError, "Install LLVM"):
                    windows_llvm.find_llvm(target, [p for p in paths if p != expected])
            env = self.stage / target
            with patch.dict(os.environ, {"ProgramFiles": str(self.stage), "GITHUB_ENV": str(env)}), \
                    patch.object(windows_llvm, "host", return_value={"target": target}), \
                    patch.object(os, "get_exec_path", return_value=[str(x64), str(arm64)]):
                if expected == arm64:
                    with self.assertRaisesRegex(RuntimeError, "LLVM ARM64 compiler"):
                        windows_llvm.main()
                    (arm64 / "clang-cl.exe").touch()
                windows_llvm.main()
            settings = [f"LIBCLANG_PATH={expected}"]
            if expected == arm64:
                compiler = (arm64 / "clang-cl.exe").as_posix()
                settings += ["CMAKE_GENERATOR=Ninja", f"CMAKE_C_COMPILER={compiler}",
                             f"CMAKE_CXX_COMPILER={compiler}", "CXXFLAGS_aarch64_pc_windows_msvc=-EHsc"]
            self.assertEqual(env.read_text(encoding="utf-8").splitlines(), settings)

    def test_macos_minimum_checks_every_slice_and_ignores_build_sdk(self):
        exe = self.stage / "ffmpeg"
        old = "cmd LC_VERSION_MIN_MACOSX\n    cmdsize 16\n    version 10.15.1\n    sdk 27.2\n"
        current = "cmd LC_BUILD_VERSION\n    platform 1\n    minos 11.0\n    sdk 27.2\n"
        package.check_macos_minimum(exe, old + current)
        package.check_macos_minimum(exe, current.replace("11.0", "11.0.0"))
        for deployment in ["11.0.1", "11.1", "27.2"]:
            with self.assertRaisesRegex(ValueError, "ffmpeg requires macOS"):
                package.check_macos_minimum(exe, current + current.replace("11.0", deployment))
        with self.assertRaisesRegex(ValueError, "No macOS deployment target"):
            package.check_macos_minimum(exe, "sdk 27.2")

    def test_only_memory_heavy_desktops_default_to_one_job_on_hosted_runners(self):
        with patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}, clear=True):
            for app in ("photocraft", "vectorcraft"):
                self.assertEqual(desktop.build_environment(app)["CARGO_BUILD_JOBS"], "1")
            for app in ("filmcraft", "effectcraft", "soundcraft", "anicraft"):
                self.assertNotIn("CARGO_BUILD_JOBS", desktop.build_environment(app))
            os.environ["CARGO_BUILD_JOBS"] = "3"
            self.assertEqual(desktop.build_environment("vectorcraft")["CARGO_BUILD_JOBS"], "3")
        with patch.dict(os.environ, {}, clear=True):
            self.assertNotIn("CARGO_BUILD_JOBS", desktop.build_environment("photocraft"))

    def test_offline_release_uploads_only_installers_and_signed_feed_also_gets_editors(self):
        for feed in [False, True]:
            with self.subTest(feed=feed):
                folder = self.stage / str(feed)
                stage = folder / "stage"
                installers = folder / "installers"
                editors = stage / "editors"
                for directory in [installers, editors]:
                    directory.mkdir(parents=True)
                (installers / "Studio.dmg").write_bytes(b"installer")
                (editors / "video.tar.zst").write_bytes(b"archive")
                (editors / "video.json").write_bytes(b"info")
                package.collect_artifacts(stage, folder, feed)
                expected = {"Studio.dmg": b"installer"}
                if feed:
                    expected.update({"video.tar.zst": b"archive", "video.json": b"info"})
                actual = {p.name: p.read_bytes() for p in (folder / "artifacts").iterdir()}
                self.assertEqual(actual, expected)
                self.assertEqual((editors / "video.tar.zst").exists(), not feed)

    def test_local_package_is_bound_to_its_own_catalog_and_cannot_publish(self):
        def simulate(command, cwd, env, check):
            self.assertTrue(check)
            self.assertEqual(cwd, package_offline.ROOT)
            self.assertTrue(env.keys().isdisjoint(package_offline.PUBLISHER_ENV - {"CUTROOM_INDEX_PUBLIC_KEY"}))
            if "offline-snapshot" in command:
                self.assertEqual(command[-1], self.stage)
                (self.stage / "index.pub").write_text("ephemeral-public-key\n")

        for native in [False, True]:
            with self.subTest(native=native), patch.dict(
                os.environ, dict.fromkeys(package_offline.PUBLISHER_ENV, "must-be-filtered")
            ), patch.object(package_offline.subprocess, "run", side_effect=simulate) as run:
                package_offline.build(self.stage, native)
            tools, snapshot, workspace, verify = run.call_args_list
            self.assertIn("xtask", tools.args[0])
            self.assertIn("offline-snapshot", snapshot.args[0])
            self.assertIn("--workspace", workspace.args[0])
            for call in [tools, snapshot]:
                self.assertNotIn("CUTROOM_INDEX_PUBLIC_KEY", call.kwargs["env"])
            for call in [workspace, verify]:
                self.assertEqual(call.kwargs["env"]["CUTROOM_INDEX_PUBLIC_KEY"], "ephemeral-public-key")
            self.assertEqual(verify.args[0][1:4], ["scripts/package.py", "--offline-catalog", self.stage])
            self.assertEqual("--native" in verify.args[0], native)
        output = self.stage / "prepared"
        with patch.object(package_offline.subprocess, "run", side_effect=simulate) as run:
            package_offline.build(self.stage, False, output)
        staging = run.call_args_list[-1]
        self.assertEqual(staging.args[0][1:], ["stage-shell", output, "--offline-catalog", self.stage])
        self.assertEqual(staging.kwargs["env"]["CUTROOM_INDEX_PUBLIC_KEY"], "ephemeral-public-key")

    def test_local_two_editor_package_keeps_matched_signed_archives_separate(self):
        def simulate(command, cwd, env, check):
            self.assertTrue(check)
            self.assertEqual(cwd, package_offline.ROOT)
            if "offline-snapshot" in command:
                (self.stage / "index.pub").write_text("per-build-public-key")
        with patch.object(package_offline.subprocess, "run", side_effect=simulate) as run:
            package_offline.build(self.stage, True, separate=True)
        _, create, compile_app, verify = run.call_args_list
        self.assertIn("offline-snapshot", create.args[0])
        self.assertEqual(compile_app.kwargs["env"]["CUTROOM_INDEX_PUBLIC_KEY"], "per-build-public-key")
        self.assertEqual(verify.args[0][1:], ["scripts/package.py", "--native"])
        self.assertNotIn("CUTROOM_INDEX_URL", compile_app.kwargs["env"])

    def test_mac_local_build_verifies_final_pair_and_preserves_previous_archives(self):
        output = self.stage / f"{APP} Editors"
        content = self.stage / f"{APP}.app/Contents"
        work = self.stage / "temporary snapshot"
        work.mkdir()
        (work / "index.json").write_bytes(b"signed catalog")

        def check_pair(location, native):
            self.assertEqual(location, content)
            self.assertTrue(native)
            self.assertFalse(work.exists())
            self.assertEqual((output / "index.json").read_bytes(), b"signed catalog")

        with patch.object(package_offline, "DIST", self.stage), \
                patch.object(package_offline.sys, "platform", "darwin"), \
                patch.object(package_offline, "build") as build, \
                patch.object(package_offline, "verify", side_effect=check_pair) as verify:
            package_offline.separate_build(work, True)
            with self.assertRaisesRegex(ValueError, "previous signed editor folder"):
                package_offline.separate_build(work, True)
            build.assert_called_once_with(work, True, separate=True)
            verify.assert_called_once_with(content, native=True)
            output.rename(work)
            (work / "index.json").unlink()
            with self.assertRaisesRegex(ValueError, "separate signed editor catalog"):
                package_offline.separate_build(work, True)
            verify.assert_called_once()

    def test_linux_local_build_launches_portable_image_beside_its_catalog(self):
        installers = self.stage / "installers"
        installers.mkdir()
        target = "linux-aarch64"
        image = installers / f"{APP.replace(' ', '-')}-{VERSION}-{target}.AppImage"
        image.touch()
        work = self.stage / "fresh"
        work.mkdir()
        (work / "index.json").write_text('{"revision":5}', encoding="utf-8")

        def launch(command, cwd, env, check, timeout):
            self.assertEqual(command, [image.resolve(), "--default-check", cwd, "--output", cwd / "projects"])
            self.assertEqual(env["APPIMAGE_EXTRACT_AND_RUN"], "1")
            self.assertEqual(env["CUTROOM_VERIFY_OFFLINE_STORE"], "1")
            self.assertNotIn("CUTROOM_MODULE_DIR", env)
            self.assertNotIn("CUTROOM_INDEX_PUBLIC_KEY", env)
            self.assertNotEqual(cwd, installers)
            self.assertTrue(check and timeout)
            self.assertTrue((installers / f"{APP} Editors/index.json").is_file())
            project = cwd / "projects/launch-demo.cutroom"
            project.mkdir(parents=True)
            (project / "index.sqlite").touch()
            shots = {"bundled": {"available": [0, 1, 2]}, "first-run": {"native": True},
                     "offline-updates": {"catalog_revision": 5},
                     "all-editors": {"toolbar": {"tools": list(range(7))}}}
            for n, editor in enumerate(["photo", "sound", "vector", "animation"], 4):
                shots[f"added-{editor}"] = {"available": list(range(n))}
            (cwd / "smoke.json").write_text(json.dumps({"error": None, "shots": shots}), encoding="utf-8")

        with patch.object(package_offline, "DIST", self.stage), \
                patch.object(package_offline.sys, "platform", "linux"), \
                patch.object(package_offline, "host", return_value={"target": target}), \
                patch.object(package_offline, "build") as build, \
                patch.object(verify_package, "ROOT", self.stage), \
                patch.object(verify_package.subprocess, "run", side_effect=launch) as run:
            with self.assertRaisesRegex(ValueError, "beside the AppImage"):
                verify_package.verify_local_appimage(image)
            package_offline.separate_build(work, True)
            build.assert_called_once_with(work, True, separate=True)
            run.assert_called_once()
            with self.assertRaisesRegex(ValueError, "previous signed editor folder"):
                package_offline.separate_build(work, True)
            (installers / f"{APP} Editors/index.json").write_text('{"revision":6}', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "verify its update catalog"):
                verify_package.verify_local_appimage(image)

    def test_matrix_matches_the_release_inventory_and_locks(self):
        expected = {f"{osname}-{arch}" for osname in ("macos", "windows", "linux")
                    for arch in ("aarch64", "x86_64")}
        self.assertEqual(set(TARGETS), expected)
        self.assertEqual(len(MATRIX), 6)
        self.assertEqual(len({row["triple"] for row in MATRIX}), 6)
        self.assertEqual({r["target"] for r in MATRIX if r["e2e"]}, {"linux-x86_64", "macos-aarch64"})
        self.assertCountEqual([target for group in ARCHIVES.values() for target in group], expected)
        for pin in pins().values():
            for key, group in ARCHIVES.items():
                self.assertRegex(pin[key], "^[0-9a-f]{64}$")
                self.assertEqual(len({filename(pin, target) for target in group}), 1)
        files = publish.installers(self.stage)
        self.assertEqual(len(files), 14)
        self.assertEqual(len([p for p in files if p.suffix != ".exe"]), 12)
        for file in files[:-1]:
            file.write_bytes(b"installer")
        with self.assertRaises(ValueError):
            publish.upload_files(False, self.stage)
        files[-1].write_bytes(b"manifest")
        *release, checksums = publish.upload_files(False, self.stage)
        self.assertEqual(files, release)
        self.assertEqual(checksums.read_text().splitlines(),
                         [f"{sha256(file)}  {file.name}" for file in files])
        for exe in (file for file in files if file.suffix == ".exe"):
            exe.unlink()
            with self.assertRaises(ValueError):
                publish.upload_files(False, self.stage)
            exe.write_bytes(b"installer")

    def test_setup_has_one_embedded_msi_and_the_msi_owns_the_uninstall_entry(self):
        ns = {"w": "http://wixtoolset.org/schemas/v4/wxs",
              "b": "http://wixtoolset.org/schemas/v4/wxs/bal"}
        msi = self.stage / "Package with spaces.msi"
        codes = set()
        for cpu in ["arm64", "x64"]:
            spec = package.setup_xml(self.stage, msi, cpu)
            bundle = ET.fromstring(spec).find("w:Bundle", ns)
            self.assertEqual(bundle.attrib["Version"], VERSION)
            self.assertEqual(bundle.attrib["Name"], APP)
            self.assertEqual(bundle.attrib["Compressed"], "yes")
            self.assertEqual(bundle.attrib["DisableRemove"], "yes")
            self.assertEqual(bundle.attrib["DisableModify"], "yes")
            codes.add(bundle.attrib["UpgradeCode"])
            wizard = bundle.find("w:BootstrapperApplication/b:WixStandardBootstrapperApplication", ns)
            self.assertEqual(wizard.attrib["LicenseUrl"], "")
            self.assertEqual(wizard.attrib["LogoFile"], str(self.stage / "App.iconset/icon_32x32@2x.png"))
            embedded, = list(bundle.find("w:Chain", ns))
            self.assertEqual(embedded.tag, "{" + ns["w"] + "}MsiPackage")
            self.assertEqual(embedded.attrib["SourceFile"], str(msi))
            self.assertEqual(embedded.attrib["Visible"], "yes")
            self.assertNotIn("DownloadUrl", embedded.attrib)
        self.assertEqual(len(codes), 2)
        with self.assertRaises(KeyError):
            package.setup_xml(self.stage, msi, "x86")

    def test_setup_verifies_exactly_one_unchanged_msi_and_the_native_architecture(self):
        folder = self.stage / "expanded bundle"
        folder.mkdir()
        original = self.stage / "tested.msi"
        original.write_bytes(b"original")
        setup = self.stage / "setup.exe"
        payload = folder / "installer.msi"
        for cpu, machine in [("x64", b"\x64\x86"), ("arm64", b"\x64\xaa")]:
            with self.subTest(cpu=cpu):
                setup.write_bytes(b"MZ" + b"\0" * 58 + (64).to_bytes(4, "little") + b"PE\0\0" + machine)
                payload.write_bytes(original.read_bytes())
                package.verify_setup(setup, cpu, original, folder)
                other = "x64" if cpu == "arm64" else "arm64"
                with self.assertRaisesRegex(ValueError, "processor"):
                    package.verify_setup(setup, other, original, folder)
                additional = folder / "second.msi"
                additional.write_bytes(original.read_bytes())
                with self.assertRaisesRegex(ValueError, "MSI"):
                    package.verify_setup(setup, cpu, original, folder)
                additional.unlink()
                payload.write_bytes(b"tampered")
                with self.assertRaisesRegex(ValueError, "MSI"):
                    package.verify_setup(setup, cpu, original, folder)
                payload.unlink()
                with self.assertRaisesRegex(ValueError, "MSI"):
                    package.verify_setup(setup, cpu, original, folder)

    def test_windows_architectures_have_distinct_upgrade_codes_and_a_shortcut(self):
        payload = self.stage / "payload"
        paths = [payload / "bin" / f"{APP}.exe", payload / "bin/cutroom-cli.exe",
                 *(payload / f"Resources/modules/{editor}/LICENSE-MIT" for editor in ("video", "motion"))]
        for item in paths:
            item.parent.mkdir(parents=True, exist_ok=True)
            item.write_bytes(b"payload")
        codes = set()
        ns = {"w": "http://wixtoolset.org/schemas/v4/wxs"}
        for arch in ("x64", "arm64"):
            xml = package.windows_xml(payload, self.stage / "App.ico", arch)
            self.assertEqual(xml, package.windows_xml(payload, self.stage / "App.ico", arch))
            info = ET.fromstring(xml).find("w:Package", ns)
            self.assertEqual(info.attrib["Version"], VERSION)
            upgrade = info.find("w:MajorUpgrade", ns)
            self.assertEqual(upgrade.attrib["AllowSameVersionUpgrades"], "yes")
            self.assertIn("DowngradeErrorMessage", upgrade.attrib)
            self.assertNotIn("AllowDowngrades", upgrade.attrib)
            codes.add(info.attrib["UpgradeCode"])
            self.assertCountEqual([Path(item.attrib["Source"]) for item in info.findall(".//w:File", ns)], paths)
            self.assertCountEqual([item.attrib["Id"] for item in info.findall(".//w:Component", ns)],
                                  [item.attrib["Id"] for item in info.findall(".//w:ComponentRef", ns)])
            shortcut, = info.findall(".//w:File/w:Shortcut", ns)
            self.assertEqual(shortcut.attrib["Name"], APP)
            self.assertEqual(shortcut.attrib["Directory"], "AppMenu")
            cleanup, = info.findall(".//w:Component/w:RemoveFolder", ns)
            self.assertEqual(cleanup.attrib["On"], "uninstall")
            self.assertEqual(cleanup.attrib["Directory"], shortcut.attrib["Directory"])
        self.assertEqual(len(codes), 2)

    def test_linux_desktop_entry_icon_and_pinned_flatpak_input(self):
        payload = self.stage / "payload"
        (payload / "bin").mkdir(parents=True)
        for program in (APP, "cutroom-cli"):
            (payload / "bin" / program).write_text(program)
        icons = self.stage / "App.iconset"
        icons.mkdir()
        (icons / "icon_512x512.png").write_bytes(b"icon")
        # Creating POSIX symlinks needs privileges on Windows. Capture and
        # check their literal targets on every host.
        with patch.object(Path, "symlink_to", autospec=True) as symlink:
            image, desktop, icon = package_linux.layout(self.stage)
        self.assertEqual([(call.args[0].name, call.args[1]) for call in symlink.call_args_list],
                         [("cutroom", f"../lib/cutroom/bin/{APP}"),
                          ("cutroom-cli", "../lib/cutroom/bin/cutroom-cli")])
        self.assertEqual((image / "usr/lib/cutroom/bin" / APP).read_text(), APP)
        self.assertIn(f"Icon={package_linux.ID}\n", desktop.read_text())
        self.assertEqual(icon.name, package_linux.ID + ".png")
        self.assertEqual(icon.read_bytes(), b"icon")
        metadata = image / "usr/share/metainfo" / f"{package_linux.ID}.metainfo.xml"
        component = ET.parse(metadata).getroot()
        self.assertEqual(component.findtext("id"), package_linux.ID)
        self.assertEqual(component.findtext("launchable"), desktop.name)
        self.assertEqual(component.findtext("name"), APP)
        self.assertEqual(component.findtext("metadata_license"), "CC0-1.0")
        self.assertTrue(component.findtext("screenshots/screenshot/image").endswith("/docs/screenshots/video.png"))
        self.assertTrue(component.findtext("description/p"))
        for cpu in ("x86_64", "aarch64"):
            deb = self.stage / f"{APP}-linux-{cpu}.deb"
            deb.write_text(cpu)
            info = package_linux.manifest(deb)
            self.assertEqual(info["id"], package_linux.ID)
            module, = info["modules"]
            src, = module["sources"]
            self.assertEqual(src["path"], deb.name)
            self.assertEqual(src["dest-filename"], "package.deb")
            self.assertEqual(module["build-commands"][0], f"echo '{sha256(deb)}  package.deb' | sha256sum -c -")
        package_linux.portable_desktop(image, desktop)
        self.assertEqual((image / package_linux.ID).read_bytes(), desktop.read_bytes())
        portable = image / "usr/share/metainfo/studio.cutroom.appdata.xml"
        self.assertEqual(ET.parse(portable).findtext("launchable"), desktop.name)
        self.assertEqual(list(portable.parent.iterdir()), [portable])

    def test_absent_credentials_skip_external_signing_and_profile_is_isolated(self):
        with patch.dict(os.environ, {k: "" for k in ("WINDOWS_CERTIFICATE", "APPLE_CERTIFICATE",
                                                      "APPLE_ID", "APPLE_TEAM_ID", "APPLE_PASSWORD")}):
            with patch.object(signing.subprocess, "run") as run:
                with signing.apple_identity() as identity:
                    self.assertIsNone(identity)
                signing.notarize(self.stage)
                signing.sign_windows(self.stage)
                run.assert_not_called()
        with patch.dict(os.environ, {"CUTROOM_CLI_DIR": str(self.stage), "CUTROOM_INDEX_URL": "forbidden"}):
            env = clean_env(self.stage)
        self.assertEqual({k for k in env if k.startswith("CUTROOM_")}, {"CUTROOM_DATA_DIR"})
        self.assertEqual(Path(env["CUTROOM_DATA_DIR"]), self.stage / "profile")

    def test_pinned_archives_yield_only_the_cli_and_bad_digests_preserve_installed_tools(self):
        for key, targets in ARCHIVES.items():
            pin = pins()["video"].copy()
            target = targets[0]
            name = "filmcraft-cli" + (".exe" if target.startswith("windows-") else "")
            archive = self.stage / filename(pin, target)
            data = target.encode()
            if archive.suffix == ".zip":
                with zipfile.ZipFile(archive, "w") as z:
                    z.writestr("editor/bin/" + name, data)
                    z.writestr("editor/bin/other", b"ignored")
            else:
                with tarfile.open(archive, "w:gz") as tar:
                    completion = tarfile.TarInfo("./editor/share/bash-completion/completions/" + name)
                    completion.size = 5
                    tar.addfile(completion, io.BytesIO(b"other"))
                    info = tarfile.TarInfo("./editor/bin/" + name)
                    info.mode = 0o755
                    info.size = len(data)
                    tar.addfile(info, io.BytesIO(data))
            pin[key] = sha256(archive)
            out = self.stage / target
            fetch_cli.fetch(pin, target, self.stage, out)
            self.assertEqual(list(out.iterdir()), [out / name])
            self.assertEqual((out / name).read_bytes(), data)
            archive.write_bytes(b"damaged")
            with self.assertRaisesRegex(ValueError, "failed verification"):
                fetch_cli.fetch(pin, target, self.stage, out)
            self.assertEqual((out / name).read_bytes(), data)

    def test_unsafe_duplicate_and_linked_members_never_install(self):
        pin = pins()["video"].copy()
        target = "macos-aarch64"
        path = self.stage / filename(pin, target)
        exe = "filmcraft-cli"
        out = self.stage / "bin"
        link = zipfile.ZipInfo(exe)
        link.external_attr = (stat.S_IFLNK | 0o755) << 16
        for items in [["../" + exe], ["/" + exe], ["C:\\" + exe], [link],
                      ["one/" + exe, "two/" + exe], ["other"]]:
            with zipfile.ZipFile(path, "w") as z:
                for entry in items:
                    z.writestr(entry, b"other")
            pin["macos_cli_sha256"] = sha256(path)
            with self.assertRaises(ValueError):
                fetch_cli.fetch(pin, target, self.stage, out)
            self.assertEqual(list(out.iterdir()), [])
        target = "linux-x86_64"
        path = self.stage / filename(pin, target)
        with tarfile.open(path, "w:gz") as archive:
            info = tarfile.TarInfo("bin/" + exe)
            info.type = tarfile.SYMTYPE
            info.linkname = "elsewhere"
            archive.addfile(info)
        pin["linux_x64_sha256"] = sha256(path)
        with self.assertRaises(ValueError):
            fetch_cli.fetch(pin, target, self.stage, out)
        self.assertEqual(list(out.iterdir()), [])
