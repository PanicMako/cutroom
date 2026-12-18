"""Stage, smoke-test and package a native shell. Run from a release build."""
import argparse
import contextlib
import os
from pathlib import Path
import plistlib
import re
import subprocess
import tempfile
import xml.etree.ElementTree as ET

from releases import APP, CARGO, DIST, ROOT, VERSION, host, sha256
from signing import apple_identity, codesign, notarize, sign_windows
from verify_package import verify

MACOS_MINIMUM = "11.0"


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def check_macos_minimum(exe, commands):
    """Check each Mach-O slice, including universal editor command lines."""
    versions = re.findall(r"^\s*minos\s+([\d.]+)", commands, flags=re.MULTILINE)
    versions.extend(re.findall(r"cmd LC_VERSION_MIN_MACOSX\s+cmdsize \d+\s+version ([\d.]+)", commands))
    if not versions:
        raise ValueError(f"No macOS deployment target in {exe.name}")
    for value in versions:
        if version_parts(value) > version_parts(MACOS_MINIMUM):
            raise ValueError(f"{exe.name} requires macOS {value}. Rebuild for {MACOS_MINIMUM} or earlier.")


def version_parts(value):
    major, minor, *rest = map(int, value.split("."))
    return major, minor, next(iter(rest), 0)


def mac_bundle(stage):
    image = stage / "image"
    image.mkdir()
    (image / "Applications").symlink_to("/Applications")
    app = image / f"{APP}.app"
    app.mkdir()
    content = app / "Contents"
    (stage / "payload").rename(content)
    run("iconutil", "-c", "icns", stage / "App.iconset", "-o", content / "Resources/App.icns")
    info = dict(CFBundleDisplayName=APP, CFBundleName=APP, CFBundleExecutable=APP,
                CFBundleIconFile="App.icns", CFBundleIdentifier="studio.cutroom.desktop",
                CFBundlePackageType="APPL", CFBundleInfoDictionaryVersion="6.0",
                CFBundleShortVersionString=VERSION, CFBundleVersion=VERSION,
                LSApplicationCategoryType="public.app-category.video", LSMinimumSystemVersion=MACOS_MINIMUM,
                NSHighResolutionCapable=True, NSPrincipalClass="NSApplication",
                NSSupportsAutomaticGraphicsSwitching=True)
    (content / "Info.plist").write_bytes(plistlib.dumps(info))
    run("plutil", "-lint", content / "Info.plist")
    for exe in list((content / "MacOS").iterdir()) + list(content.glob("Resources/modules/*/bin/*")):
        check_macos_minimum(exe, subprocess.check_output(["otool", "-arch", "all", "-l", exe], text=True))
        libs = subprocess.check_output(["otool", "-L", exe], text=True)
        for dep in libs.splitlines():
            if dep.startswith("\t") and not dep.strip().startswith(("/System/", "/usr/lib/")):
                raise ValueError(f"Unexpected third-party dylib in {exe.name}")
    return app


def macos(stage, stem, native):
    app = mac_bundle(stage)
    content = app / "Contents"
    image = stage / f"{APP}.dmg"
    with apple_identity() as identity:
        for exe in sorted(content.glob("Resources/modules/*/bin/*")) + sorted((content / "MacOS").iterdir()):
            if exe.name == APP:
                continue
            # Preserve existing valid vendor signatures in development builds.
            if not identity and subprocess.run(["codesign", "--verify", "--strict", exe],
                                               stderr=subprocess.DEVNULL).returncode == 0:
                continue
            codesign(exe, identity)
        codesign(app, identity)
        run("codesign", "--verify", "--deep", "--strict", app)
        run("hdiutil", "create", "-volname", APP, "-srcfolder", app.parent,
            "-fs", "HFS+", "-format", "UDZO", image)
        if identity:
            codesign(image, identity)
            notarize(image)
    run("hdiutil", "verify", image)
    # Verify what a user actually receives, without write access to the app.
    mount = stage / "disk image"
    mount.mkdir()
    run("hdiutil", "attach", "-nobrowse", "-noautoopen", "-readonly", "-mountpoint", mount, image)
    try:
        installed = mount / app.name
        run("codesign", "--verify", "--deep", "--strict", installed)
        verify(installed / "Contents", native)
    finally:
        run("hdiutil", "detach", mount)
    destination = stem.parent / (stem.name + ".dmg")
    image.replace(destination)
    if not os.getenv("GITHUB_ACTIONS"):
        # Keep a ready-to-open copy beside the local installer.
        local = DIST / app.name
        if local.exists():
            if not (local / "Contents/Resources/branding.toml").is_file() or local.is_symlink():
                raise ValueError(f"Move the existing {local} aside before packaging.")
            previous = stage / "previous.app"
            local.rename(previous)
            try:
                app.rename(local)
            except OSError:
                previous.rename(local)
                raise
        else:
            app.rename(local)
        print(f"Open {local}")
    return [destination]


def windows_xml(payload, icon, cpu):
    """Generate one stable key path per file, including all nested license files."""
    sub = ET.SubElement
    root = ET.Element("Wix", xmlns="http://wixtoolset.org/schemas/v4/wxs")
    upgrade = {"arm64": "EC66934B-1BE1-4650-88AE-B4AB38201388",
               "x64": "6F5847E9-21D6-493B-826C-B4D858837F5C"}[cpu]
    pkg = sub(root, "Package", Name=APP, Version=VERSION, Manufacturer=APP,
              Scope="perMachine", UpgradeCode=upgrade, InstallerVersion="500")
    # Manually built installers can share a three-part version. Replace the
    # previous build in that case so Windows keeps a single installed app.
    sub(pkg, "MajorUpgrade", AllowSameVersionUpgrades="yes",
        DowngradeErrorMessage="A newer version of [ProductName] is installed.")
    sub(pkg, "MediaTemplate", EmbedCab="yes", CompressionLevel="high")
    sub(pkg, "Icon", Id="App.exe", SourceFile=str(icon))
    sub(pkg, "Property", Id="ARPPRODUCTICON", Value="App.exe")
    start = sub(pkg, "StandardDirectory", Id="ProgramMenuFolder")
    sub(start, "Directory", Id="AppMenu", Name=APP)
    parent = sub(pkg, "StandardDirectory", Id="ProgramFiles6432Folder")
    install = sub(parent, "Directory", Id="INSTALLFOLDER", Name=APP)
    feature = sub(pkg, "Feature", Id="Complete", Title=APP, Level="1")
    dirs = {payload: install}
    for i, entry in enumerate(sorted(payload.rglob("*"))):
        parent = dirs[entry.parent]
        if entry.is_dir():
            dirs[entry] = sub(parent, "Directory", Id=f"Dir{i}", Name=entry.name)
            continue
        component = sub(parent, "Component", Id=f"Component{i}", Guid="*")
        file = sub(component, "File", Id=f"File{i}", Source=str(entry), KeyPath="yes")
        if entry == payload / "bin" / f"{APP}.exe":
            sub(file, "Shortcut", Id="Launch", Advertise="yes", Name=APP, Icon="App.exe",
                Directory="AppMenu", WorkingDirectory="INSTALLFOLDER")
            sub(component, "RemoveFolder", Id="RemoveAppMenu", Directory="AppMenu", On="uninstall")
        sub(feature, "ComponentRef", Id=f"Component{i}")
    ET.indent(root)
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)


def setup_xml(stage, msi, cpu):
    """A native WiX Burn wizard with a single embedded, already tested MSI."""
    upgrade = {"arm64": "7B794A02-9173-40F9-B3AD-932422347ABF",
               "x64": "35EC1CFF-343E-42BF-8D71-4B76BDCA7AA8"}[cpu]
    root = ET.Element("Wix", {"xmlns": "http://wixtoolset.org/schemas/v4/wxs",
                              "xmlns:bal": "http://wixtoolset.org/schemas/v4/wxs/bal"})
    # Leave the single visible Apps entry with the MSI. The in-place updater
    # uses that same installer and upgrade code even after an EXE installation.
    bundle = ET.SubElement(root, "Bundle", Name=APP, Manufacturer=APP, Version=VERSION,
                           UpgradeCode=upgrade, Compressed="yes", IconSourceFile=str(stage / "App.ico"),
                           DisableModify="yes", DisableRemove="yes")
    wizard = ET.SubElement(bundle, "BootstrapperApplication")
    ET.SubElement(wizard, "bal:WixStandardBootstrapperApplication", Theme="hyperlinkLicense",
                  LicenseUrl="", SuppressOptionsUI="yes", LogoFile=str(stage / "App.iconset/icon_32x32@2x.png"))
    chain = ET.SubElement(bundle, "Chain")
    ET.SubElement(chain, "MsiPackage", Id="Desktop", Visible="yes", SourceFile=str(msi))
    ET.indent(root)
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)


def verify_setup(setup, cpu, msi, expanded):
    machine = {"arm64": b"\x64\xaa", "x64": b"\x64\x86"}[cpu]
    with setup.open("rb") as program:
        header = program.read(64)
        program.seek(int.from_bytes(header[60:64], "little"))
        if len(header) != 64 or header[:2] != b"MZ" or program.read(6) != b"PE\0\0" + machine:
            raise ValueError("The setup executable does not match the selected processor.")
    payloads = [p for p in expanded.rglob("*") if p.suffix.lower() == ".msi"]
    if (len(payloads) != 1 or not payloads[0].is_file() or payloads[0].is_symlink()
            or not msi.stat().st_size or sha256(payloads[0]) != sha256(msi)):
        raise ValueError("Setup must contain exactly the verified MSI.")


def windows_setup(stage, msi, arch):
    spec = stage / "setup.wxs"
    spec.write_bytes(setup_xml(stage, msi, arch))
    setup = stage / "setup.exe"
    run("wix", "build", "-arch", arch, "-ext", "WixToolset.Bal.wixext", "-o", setup, spec, cwd=stage)
    if os.environ.get("WINDOWS_CERTIFICATE"):
        # Burn runs the extracted engine for elevated setup. Sign it separately
        # before sealing the complete distribution, including the MSI.
        engine = stage / "engine.exe"
        run("wix", "burn", "detach", setup, "-engine", engine, cwd=stage)
        sign_windows(engine)
        signed = stage / "signed-setup.exe"
        run("wix", "burn", "reattach", setup, "-engine", engine, "-o", signed, cwd=stage)
        signed.replace(setup)
        sign_windows(setup)
    with tempfile.TemporaryDirectory(dir=stage) as tmp:
        run("wix", "burn", "extract", setup, "-o", tmp, cwd=stage)
        verify_setup(setup, arch, msi, Path(tmp))
    return setup


def windows(stage, stem, target, native):
    payload = stage / "payload"
    sign_windows(payload)
    spec = stage / "installer.wxs"
    arch = "arm64" if target.endswith("aarch64") else "x64"
    spec.write_bytes(windows_xml(payload, stage / "App.ico", arch))
    msi = stage / "installer.msi"
    run("wix", "build", "-arch", arch, "-o", msi, spec, cwd=stage)
    sign_windows(msi)
    with tempfile.TemporaryDirectory(dir=stage) as extracted:
        run("msiexec.exe", "/a", msi, "/qn", f"TARGETDIR={extracted}")
        entry, = Path(extracted).rglob(f"{APP}.exe")
        verify(entry.parent.parent, native)
    setup = windows_setup(stage, msi, arch)
    dest = stem.parent / (stem.name + ".msi")
    wizard = stem.parent / (stem.name + ".exe")
    msi.replace(dest)
    setup.replace(wizard)
    return [wizard, dest]


def installers(stage, native):
    target = host()["target"]
    out = DIST / "installers"
    out.mkdir(parents=True, exist_ok=True)
    stem = out / f"{APP.replace(' ', '-')}-{VERSION}-{target}"
    for item in (stage / "payload").rglob("*"):
        if os.name != "nt":
            item.chmod(0o755 if item.is_dir() or item.parent.name in {"bin", "MacOS"} else 0o644)
    if target.startswith("macos-"):
        files = macos(stage, stem, native)
    elif target.startswith("windows-"):
        files = windows(stage, stem, target, native)
    else:
        from package_linux import linux
        files = linux(stage, stem, target, native)
    for file in files:
        print(f"Created {file} · {file.stat().st_size} bytes · SHA-256 {sha256(file)}")


def collect_artifacts(stage, directory, publish_editors):
    # The offline distribution already carries its own signed editor archives.
    # Only a publisher with a public feed needs copies for the release index.
    artifacts = directory / "artifacts"
    artifacts.mkdir(exist_ok=True)
    sources = [directory / "installers"]
    if publish_editors:
        sources.append(stage / "editors")
    for source in sources:
        for item in source.iterdir():
            if item.is_file():
                item.replace(artifacts / item.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline-catalog", type=Path, help="also include local, signed optional editors")
    parser.add_argument("--stage", type=Path, help="consume an existing xtask stage")
    parser.add_argument("--release-artifacts", action="store_true",
                        help="also collect the complete target input for the signing job")
    parser.add_argument("--native", action="store_true", help="also test the first-run window")
    args = parser.parse_args()
    DIST.mkdir(exist_ok=True)
    work = contextlib.nullcontext(args.stage) if args.stage else tempfile.TemporaryDirectory(dir=DIST)
    with work as folder:
        stage = Path(folder).resolve()
        if not args.stage:
            xtask = CARGO / "release" / ("xtask.exe" if os.name == "nt" else "xtask")
            cmd = [xtask, "stage-shell", stage]
            if args.offline_catalog:
                cmd += ["--offline-catalog", args.offline_catalog.resolve()]
            run(*cmd, cwd=ROOT)
        installers(stage, args.native)
        if args.release_artifacts:
            collect_artifacts(stage, DIST, bool(os.getenv("CUTROOM_INDEX_PUBLIC_KEY"))
                              and os.getenv("GITHUB_EVENT_NAME") != "workflow_dispatch")


if __name__ == "__main__":
    main()
