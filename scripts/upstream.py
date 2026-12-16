"""Resolve GitHub releases, exercise a candidate pin, and report genuine failures.

The default lock is never advanced by a build job. A publisher advances it in
a separate checkout only after all six targets pass and the catalog is signed.
"""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from urllib.parse import quote
from urllib.request import Request, urlopen

from releases import ARCHIVES, BIN, DIST, LOCK, ROOT, checksums, pins, version


class GitHub:
    def __init__(self, base="https://api.github.com", token=None):
        self.base = base
        self.token = token

    def request(self, path, body=None):
        headers = {"Accept": "application/vnd.github+json", "User-Agent": "cutroom-releases"}
        if self.token:
            headers["Authorization"] = "Bearer " + self.token
        request = Request(self.base + path, headers=headers)
        if body is not None:
            request.data = json.dumps(body).encode()
            request.add_header("Content-Type", "application/json")
        with urlopen(request, timeout=60) as response:
            return json.load(response)

    def commit(self, repo, tag):
        ref = self.request(f"/repos/{repo}/git/ref/tags/{quote(tag, safe='')}")["object"]
        for _ in range(5):
            sha = ref["sha"]
            if not re.fullmatch("[0-9a-f]{40}", sha):
                break
            if ref["type"] == "commit":
                return sha
            if ref["type"] != "tag":
                break
            ref = self.request(f"/repos/{repo}/git/tags/{sha}")["object"]
        raise ValueError("The release tag did not resolve to an immutable commit")


def validated_repo(repo):
    if not re.fullmatch("[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+", repo):
        raise ValueError("Expected an owner and repository")
    return repo


def discover(api, lock=LOCK):
    updates = []
    for module, old in pins(lock).items():
        repo = validated_repo(old["repo"])
        latest = api.request(f"/repos/{repo}/releases/latest")
        if latest.get("draft") or latest.get("prerelease"):
            continue
        tag = latest["tag_name"]
        if version(tag) > version(old["tag"]):
            updates.append({"module": module, "upstream_tag": tag})
    return updates


def candidate(api, module, tag, lock=LOCK):
    old = pins(lock)[module]
    if version(tag) < version(old["tag"]):
        raise ValueError("An automatic release cannot move the pin backwards")
    repo = validated_repo(old["repo"])
    info = api.request(f"/repos/{repo}/releases/tags/{tag}")
    if info["tag_name"] != tag or info.get("draft") or info.get("prerelease"):
        raise ValueError("The proposed tag is not a published stable release")
    proposed = {"repo": repo, "tag": tag, "commit": api.commit(repo, tag)}
    proposed.update(checksums(proposed, info))
    if tag == old["tag"] and proposed != old:
        raise ValueError("The pinned release changed in place. Check upstream before rebuilding.")
    return {"module": module, "old": old, "new": proposed}


def replacement(change, lock=LOCK):
    module = change["module"]
    prior = pins(lock)[module]
    next_pin = change["new"]
    if change["old"] != prior:
        raise ValueError("The pin changed during the build. Re-run discovery.")
    # Only literal, fixed-format fields can ever make it into the lock.
    if (next_pin["repo"] != prior["repo"] or version(next_pin["tag"]) < version(prior["tag"])
            or set(next_pin) != {"repo", "tag", "commit", *ARCHIVES}
            or not re.fullmatch("[0-9a-f]{40}", next_pin["commit"])
            or any(not re.fullmatch("[0-9a-f]{64}", next_pin[k]) for k in ARCHIVES)
            or (next_pin["tag"] == prior["tag"] and next_pin != prior)):
        raise ValueError("Unexpected candidate metadata")
    original = lock.read_text()
    group = f"[modules.{module}]"
    before, found, rest = original.partition(group)
    _, delimiter, after = rest.partition("\n[")
    if found != group:
        raise ValueError("Could not locate the module in the lock")
    fields = ("repo", "tag", "commit", *ARCHIVES)
    entry = "\n".join(f'{key} = "{next_pin[key]}"' for key in fields)
    return before + group + "\n" + entry + "\n" + delimiter + after


def atomic_write(file, data):
    with tempfile.TemporaryDirectory(dir=file.parent) as temp:
        pending = Path(temp) / file.name
        pending.write_bytes(data)
        pending.replace(file)


@contextmanager
def proposed_pin(change, lock=LOCK):
    previous = lock.read_bytes()
    atomic_write(lock, replacement(change, lock).encode())
    try:
        yield
    finally:
        atomic_write(lock, previous)


def run(*cmd):
    subprocess.run(cmd, cwd=ROOT, check=True)


def build(change, execute=run, lock=LOCK, output=DIST / "artifacts"):
    """Use the exact candidate for desktop, headless contracts and archive."""
    module = change["module"]
    with proposed_pin(change, lock):
        execute(sys.executable, "scripts/fetch-sources.py", module)
        execute(sys.executable, "scripts/build-desktop.py", "--check", module)
        execute(sys.executable, "scripts/fetch-cli.py")
        execute(sys.executable, "scripts/build-desktop.py", module)
        # No test filters. A shared mapping regression must also stop promotion.
        execute("cargo", "test", "--locked", "-p", "craft-adapter", "--", "--include-ignored")
        execute("cargo", "run", "--locked", "-p", "xtask", "--", "package-module",
                module, "--bin", BIN, "--out", output)


def report_failure(api, repo, run_id, module, tag):
    repo = validated_repo(repo)
    if not str(run_id).isdigit() or (module != "discovery" and module not in pins()):
        raise ValueError("Invalid failure report")
    if module != "discovery":
        version(tag)
    subject = "release discovery" if module == "discovery" else f"{module} {tag}"
    url = f"https://github.com/{repo}/actions/runs/{run_id}"
    return api.request(f"/repos/{repo}/issues", {
        "title": f"Upstream check failed for {subject}",
        "body": (f"[Inspect the workflow logs]({url}) before retrying. "
                 "Check the pinned source, embed patch, adapter contracts and release artifacts. "
                 "The watcher only advances a pin after the complete matrix passes.")
    })


def emit(key, value):
    line = key + "=" + value
    if os.getenv("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(line, file=output)
    else:
        print(line)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    cmds = parser.add_subparsers(required=True, dest="action")
    cmds.add_parser("discover")
    setup = cmds.add_parser("prepare")
    setup.add_argument("module", choices=pins())
    setup.add_argument("tag")
    cmds.add_parser("build")
    issue = cmds.add_parser("issue")
    issue.add_argument("module", choices=[*pins(), "discovery"])
    issue.add_argument("tag", nargs="?", default="")
    args = parser.parse_args()
    api = GitHub(token=os.environ.get("GH_TOKEN"))
    proposal = DIST / "candidate.json"
    if args.action == "discover":
        updates = discover(api)
        emit("count", str(len(updates)))
        emit("matrix", json.dumps({"include": updates}, separators=(",", ":")))
    elif args.action == "prepare":
        change = candidate(api, args.module, args.tag)
        proposal.parent.mkdir(parents=True, exist_ok=True)
        atomic_write(proposal, json.dumps(change, indent=2).encode())
        print(f"Verified {args.module} {args.tag} at {change['new']['commit']}")
    elif args.action == "build":
        build(json.loads(proposal.read_text()))
    elif args.action == "issue":
        report_failure(api, os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_RUN_ID"],
                       args.module, args.tag)


if __name__ == "__main__":
    main()
