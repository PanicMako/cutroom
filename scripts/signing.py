"""Optional installer signing. Keep certificates and credentials out of build files."""
import base64
from contextlib import contextmanager
import os
from pathlib import Path
import re
import secrets
import shlex
import subprocess
import tempfile

from releases import ROOT


def private(*args):
    # CalledProcessError includes argv. Suppress it and tool output for commands
    # that take a password, and rely on the non-secret verification step below.
    result = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if result.returncode:
        raise RuntimeError("Signing failed. Check the release certificate and keychain credentials.")
    return result.stdout.decode()


@contextmanager
def apple_identity():
    encoded = os.environ.get("APPLE_CERTIFICATE")
    if not encoded:
        print("No Developer ID certificate. Using ad hoc macOS signatures.")
        yield None
        return
    with tempfile.TemporaryDirectory() as tmp:
        password = secrets.token_hex(32)
        keychain = str(Path(tmp) / "build.keychain-db")
        certificate = Path(tmp) / "signing.p12"
        certificate.write_bytes(base64.b64decode(encoded, validate=True))
        original = shlex.split(private("security", "list-keychains", "-d", "user"))
        private("security", "create-keychain", "-p", password, keychain)
        try:
            private("security", "unlock-keychain", "-p", password, keychain)
            private("security", "set-keychain-settings", "-lut", "7200", keychain)
            private("security", "import", certificate, "-k", keychain, "-P",
                    os.environ.get("APPLE_CERTIFICATE_PASSWORD", ""), "-T", "/usr/bin/codesign")
            private("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:",
                    "-s", "-k", password, keychain)
            private("security", "list-keychains", "-d", "user", "-s", keychain, *original)
            ids = private("security", "find-identity", "-v", "-p", "codesigning", keychain)
            matches = re.findall(r'([A-F0-9]{40}) "Developer ID Application:', ids)
            if len(matches) != 1:
                raise ValueError("Provide one valid Developer ID Application identity.")
            yield matches[0]
        finally:
            private("security", "list-keychains", "-d", "user", "-s", *original)
            private("security", "delete-keychain", keychain)


def codesign(path, identity):
    options = ["--options", "runtime", "--timestamp"] if identity else []
    subprocess.run(["codesign", "--force", "--sign", identity or "-", *options, path], check=True)
    subprocess.run(["codesign", "--verify", "--strict", path], check=True)


def notarize(path):
    if not all(os.environ.get(k) for k in ("APPLE_ID", "APPLE_PASSWORD", "APPLE_TEAM_ID")):
        print("No complete notarization credentials. Skipping Apple notarization.")
        return
    import json
    result = private("xcrun", "notarytool", "submit", path, "--wait", "--output-format", "json",
                     "--apple-id", os.environ["APPLE_ID"], "--password", os.environ["APPLE_PASSWORD"],
                     "--team-id", os.environ["APPLE_TEAM_ID"])
    info = json.loads(result)
    if info.get("status") != "Accepted":
        raise RuntimeError(f"Apple did not accept submission {info.get('id')}. Check the notary log.")
    subprocess.run(["xcrun", "stapler", "staple", path], check=True)
    subprocess.run(["xcrun", "stapler", "validate", path], check=True)


def sign_windows(path):
    if not os.environ.get("WINDOWS_CERTIFICATE"):
        print("No Windows signing certificate. Leaving the installer unsigned.")
        return
    subprocess.run(["pwsh", "-NoProfile", "-File", ROOT / "scripts/sign-windows.ps1", path], check=True)
