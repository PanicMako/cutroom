"""Scan stable tags, build the exact six-editor combination and publish one signed update."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import tomllib

import channel
import publish
from releases import CARGO, DIST, LOCK, MATRIX, ROOT, TARGETS, host, pins, sha256, version
from upstream import GitHub, atomic_write, candidate, emit, replacement, validated_repo

PLAN = DIST / "weekly.json"
PREVIOUS = DIST / "previous"
CONTRACTS = ("cargo", "test", "--locked", "-p", "craft-adapter", "--", "--include-ignored")


def newest(api, repo):
    """GitHub's 'latest' flag may be assigned manually to an older release."""
    versions = []
    page = 1
    while True:
        batch = api.request(f"/repos/{validated_repo(repo)}/releases?per_page=100&page={page}")
        if not isinstance(batch, list):
            raise ValueError("Expected a GitHub release list")
        for release in batch:
            if release.get("draft") or release.get("prerelease"):
                continue
            try:
                versions.append((version(release["tag_name"]), release["tag_name"]))
            except ValueError:
                continue
        if len(batch) < 100:
            break
        page += 1
    if not versions:
        raise ValueError(f"No published stable release for {repo}")
    return max(versions)[1]


def resolve(api, lock=LOCK):
    changes = []
    for module, old in pins(lock).items():
        tag = newest(api, old["repo"])
        # Verify moved tags and artifact digests even for unchanged dependencies.
        change = candidate(api, module, tag, lock)
        print(module, tag, change["new"]["commit"], flush=True)
        changes.append(change)
    return {"baseline": sha256(lock), "changes": changes}


def materialize(plan, lock=LOCK):
    """Regenerate a canonical lock. Never write TOML supplied by an artifact."""
    modules = pins(lock)
    changes = plan["changes"]
    if (sha256(lock) != plan["baseline"] or len(modules) != 6
            or [c["module"] for c in changes] != list(modules)):
        raise ValueError("The source lock changed, is incomplete or contains duplicate editors")
    with tempfile.TemporaryDirectory() as directory:
        staged = Path(directory) / "index.toml"
        staged.write_bytes(lock.read_bytes())
        for change in changes:
            text = replacement(change, staged)
            if change["old"] != change["new"]:
                staged.write_bytes(text.encode())
        return staged.read_bytes()


@contextmanager
def proposed(plan, lock=LOCK):
    data = materialize(plan, lock)
    before = lock.read_bytes()
    if data != before:
        atomic_write(lock, data)
    try:
        yield data
    finally:
        if lock.read_bytes() != before:
            atomic_write(lock, before)


def current(data, directory):
    """An empty or partially seeded channel needs a first full matrix."""
    public = directory / "public/index.json"
    if not public.is_file():
        return False
    lock = tomllib.loads(data.decode())
    source = json.loads(public.read_bytes())
    if source.get("schema") != 1 or not isinstance(source.get("revision"), int) or source["revision"] <= 0:
        return False
    modules = source["modules"]
    for name, pin in lock["modules"].items():
        build = f'{pin["tag"][1:]}+cutroom.{lock["bundle_revision"]}'
        versions = [m for m in modules if m["id"] == name and m["version"] == build]
        if len(versions) != 1:
            return False
        m = versions[0]
        if (m["upstream"] != {key: pin[key] for key in ("commit", "tag", "repo")}
                or m["embed_tiers"] != dict.fromkeys(("macos","windows","linux"), 3)
                or set(m["artifacts"]) != set(TARGETS)):
            return False
        for target, item in m["artifacts"].items():
            filename = f"/{name}-{build.replace('+', '_')}-{target}.tar.zst"
            if (not isinstance(item, dict) or not item.get("url", "").startswith("https://")
                    or not item["url"].endswith(filename)
                    or not re.fullmatch("[a-f0-9]{64}", item.get("sha256", ""))
                    or not 0 < item.get("size", 0) <= 2 * 1024**3):
                return False
    return len(lock["modules"]) == 6


def live_channel(folder):
    parent = channel.previous(folder)
    if parent:
        env = {name: value for name, value in os.environ.items()
               if name not in ("GH_TOKEN", "GITHUB_TOKEN", "INDEX_SIGNING_KEY")}
        subprocess.run(["cargo", "run", "--locked", "-p", "module-manager",
                        "--example", "verify_channel", "--", folder], check=True, cwd=ROOT, env=env)
    return parent


def needs_build(data, folder):
    # A review can still be open after its artifacts are in service. Check
    # the deployed channel, even if the default branch says it is current.
    return not live_channel(folder) or not current(data, folder)


def matrix(override):
    custom = json.loads(override or "{}")
    if (not isinstance(custom, dict) or set(custom) - set(TARGETS)
            or any(not isinstance(label, str) or not re.fullmatch(r"[A-Za-z0-9._-]+", label)
                   for label in custom.values())):
        raise ValueError("Runner overrides must map target names to native runner labels")
    return {"include": [dict(row, runner=custom.get(row["target"], row["runner"])) for row in MATRIX]}


def execute(*cmd):
    print("+", *cmd, flush=True)
    subprocess.run(cmd, check=True, cwd=ROOT, stdin=subprocess.DEVNULL)


def build(plan, target, run=execute, lock=LOCK, assets=publish.ASSETS, clean=False):
    if target != host()["target"]:
        raise ValueError("The runner does not match the requested native architecture")
    with proposed(plan, lock):
        run(sys.executable, "scripts/fetch-sources.py")
        run(sys.executable, "scripts/build-desktop.py", "--check")
        run(sys.executable, "scripts/fetch-cli.py")
        for pair in (("video", "motion"), ("photo", "sound"), ("vector", "animation")):
            run(sys.executable, "scripts/build-desktop.py", *pair)
            if clean:
                run("cargo", "clean", "--target-dir", CARGO / "craft-desktop")
        run(*CONTRACTS)
        run("just", "single-window-check")
        for module in pins(lock):
            run("cargo", "run", "--locked", "-p", "xtask", "--", "package-module", module,
                "--out", assets)


def review(api, repo, branch, base, plan, tag, run_id):
    changes = plan["changes"]
    rows = [f'| {c["module"]} | {c["old"]["tag"]} | {c["new"]["tag"]} | `{c["new"]["commit"]}` |'
            for c in changes]
    body = (f"[Release and signatures](https://github.com/{repo}/releases/tag/{tag}) · "
            f"[Native checks](https://github.com/{repo}/actions/runs/{run_id})\n\n"
            "All six targets passed the patch, contract and single-window checks. "
            "Merge this change to use the tested pins in future source builds.\n\n"
            "| Editor | From | To | Commit |\n|---|---|---|---|\n" + "\n".join(rows))
    result = api.request(f"/repos/{validated_repo(repo)}/pulls", {
        "title": f"Update the six editor pins and signed catalog ({tag})",
        "head": branch, "base": base, "body": body})
    if not isinstance(result.get("number"), int):
        raise ValueError("The pin update pull request was not created")


def deliver(api, repo, base, run_id, plan, tag, parent, files):
    branch = "cutroom/weekly-" + tag
    publish.git("push", "origin", "HEAD:refs/heads/" + branch)
    publish.upload(repo, tag, files, channel.git("rev-parse", "HEAD"), False)
    review(api, repo, branch, base, plan, tag, run_id)
    # This must be last. No job edits the public index before this point.
    channel.promote(parent, "Publish " + tag)


def publish_week(api):
    key = os.environ.pop("INDEX_SIGNING_KEY", "")
    if not key or not os.environ.get("CUTROOM_INDEX_PUBLIC_KEY"):
        raise ValueError("Configure both minisign keys before enabling weekly publication")
    repo = validated_repo(os.environ["GITHUB_REPOSITORY"])
    base = os.environ["DEFAULT_BRANCH"]
    if channel.git("rev-parse", "HEAD") != os.environ["GITHUB_SHA"]:
        raise ValueError("The default branch moved during this matrix. Re-run the weekly scan.")
    plan = json.loads(PLAN.read_bytes())
    if resolve(api) != plan:
        raise ValueError("The upstream release or its digests changed while building")
    run_id = os.environ["GITHUB_RUN_ID"]
    run = run_id + "-" + os.environ["GITHUB_RUN_ATTEMPT"]
    if not re.fullmatch(r"[0-9]{1,20}-[0-9]{1,20}", run):
        raise ValueError("Invalid workflow run")
    parent = live_channel(PREVIOUS)
    with proposed(plan) as data:
        if parent and current(data, PREVIOUS):
            print("The active channel already has this complete matrix.")
            return
        tag = f"editors-{hashlib.sha256(data).hexdigest()[:16]}-{run}"
        flags = ["--weekly", run]
        if parent:
            flags.extend(["--previous", PREVIOUS])
        publish.sign(key, repo, tag, flags)
        with publish.promotion(None) as staged:
            files = publish.validate_and_commit(tag, [LOCK, *staged])
            deliver(api, repo, base, run_id, plan, tag, parent, files)


def failure(api, repo, run_id, failed):
    if not re.fullmatch("[0-9]+", run_id) or not re.fullmatch("[a-z, ]+", failed):
        raise ValueError("Invalid workflow status")
    link = f"https://github.com/{validated_repo(repo)}/actions/runs/{run_id}"
    api.request(f"/repos/{repo}/issues", {
        "title": f"Weekly editor update failed in {failed} (run {run_id})",
        "body": (f"[Inspect the job logs]({link}) · [Download all logs]({link}/logs)\n\n"
                 "Check the source pins, patch application, native build, adapter contracts, "
                 "single-window results and release signatures. Check the channel head before retrying.")})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["scan", "build", "publish", "issue"])
    args = parser.parse_args()
    api = GitHub(token=os.getenv("GH_TOKEN"))
    if args.action == "scan":
        plan = resolve(api)
        data = materialize(plan)
        PLAN.parent.mkdir(parents=True, exist_ok=True)
        atomic_write(PLAN, json.dumps(plan, indent=2).encode())
        emit("targets", json.dumps(matrix(os.getenv("NATIVE_RUNNERS")), separators=(",", ":")))
        with tempfile.TemporaryDirectory() as folder:
            emit("needed", str(needs_build(data, Path(folder) / "channel")).lower())
    elif os.getenv("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Use just watch-check for a local release rehearsal")
    elif args.action == "build":
        with tempfile.TemporaryDirectory() as folder:
            os.environ["CUTROOM_DATA_DIR"] = folder
            os.environ["CUTROOM_CLI_DIR"] = str(ROOT / "third_party/bin")
            build(json.loads(PLAN.read_bytes()), os.environ["NATIVE_TARGET"], clean=True)
    elif args.action == "publish":
        publish_week(api)
    else:
        failure(api, os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_RUN_ID"],
                os.environ["FAILED_JOBS"])


if __name__ == "__main__":
    main()
