"""Promote a verified matrix from a protected GitHub Actions job.

Only the publisher checks out the writable default branch. The native build
jobs never see the module signing key or a token that could advance a pin.
"""
import argparse
import channel
from contextlib import contextmanager
import json
import os
import re
import subprocess

from downloads import filenames, release_notes
from releases import APP, CARGO, DIST, LOCK, ROOT, TARGETS, VERSION, module_tag, pins, sha256
from upstream import GitHub, atomic_write, candidate, replacement, validated_repo

INDEX_FILES = ("index.json", "index.json.minisig", "index.pub")
NEXT = DIST / "next"
ASSETS = DIST / "artifacts"


def prepare(api, module, tag, lock=LOCK, proposal=DIST / "candidate.json"):
    # The publisher independently verifies the source tag and every distribution
    # against GitHub, without trusting metadata returned by an upstream build.
    change = candidate(api, module, tag, lock)
    if change != json.loads(proposal.read_text()):
        raise ValueError("The upstream release or the baseline pin changed during the build")
    return change


@contextmanager
def promotion(change, source=NEXT, lock=LOCK):
    """Stage the source and public catalogs together. Roll back local failures."""
    dest = lock.parent
    contents = {}
    if change:
        contents[lock] = replacement(change, lock).encode()
    for prefix in ("", "public"):
        for name in INDEX_FILES:
            contents[dest / prefix / name] = (source / prefix / name).read_bytes()
    original = {p: p.read_bytes() if p.exists() else None for p in contents}
    try:
        for file, data in contents.items():
            file.parent.mkdir(exist_ok=True)
            atomic_write(file, data)
        yield list(contents)
    except BaseException:
        for file, data in original.items():
            if data is None:
                file.unlink(missing_ok=True)
            else:
                atomic_write(file, data)
        raise


def installers(assets=ASSETS):
    return [assets / name for target in TARGETS for name in filenames(target)]


def upload_files(signed, assets=ASSETS, source=NEXT):
    if signed:
        names = json.loads((source / "upload.json").read_text())
        files = ([assets / name for name in names]
                 + [source / "signatures" / (name + ".minisig") for name in names]
                 + [source / "public" / name for name in INDEX_FILES])
    else:
        files = installers(assets)
    if (not files or len({p.name for p in files}) != len(files) or
            any(not p.is_file() or p.is_symlink() or p.stat().st_size == 0 or
                p.parent not in {assets, source / "signatures", source / "public"} or
                not re.fullmatch("[a-zA-Z0-9._-]+", p.name) for p in files)):
        raise ValueError("Incomplete release or unsafe asset names")
    digest_list = assets / "SHA256SUMS"
    digest_list.write_text("".join(f"{sha256(p)}  {p.name}\n" for p in files))
    return files + [digest_list]


def upload(repo, tag, files, commit, is_shell):
    # Assets are attached before the release is made public. A partially
    # uploaded release cannot become the source of a catalog update.
    target = ["--verify-tag"] if is_shell else ["--target", commit]
    notes = release_notes(repo, tag, files) if is_shell else "See SHA256SUMS for artifact digests."
    subprocess.run(["gh", "release", "create", tag, "--repo", repo, *target,
                    "--title", f"{APP} {tag}", "--notes", notes,
                    "--draft", *files], check=True)
    view = json.loads(subprocess.check_output(
        ["gh", "release", "view", tag, "--repo", repo, "--json", "assets,isDraft"]))
    assets = {a["name"]: a for a in view["assets"]}
    if not view["isDraft"] or len(assets) != len(files):
        raise ValueError("Unexpected assets in the draft release")
    for file in files:
        item = assets.get(file.name)
        if (not item or item["size"] != file.stat().st_size or
                (item.get("digest") and item["digest"] != "sha256:" + sha256(file))):
            raise ValueError(f"Check the draft upload of {file.name}")
    subprocess.run(["gh", "release", "edit", tag, "--repo", repo, "--draft=false",
                    "--latest" if is_shell else "--latest=false"], check=True)


def git(*args):
    subprocess.run(["git", *args], cwd=ROOT, check=True)


def configuration(module, ref):
    repo = validated_repo(os.environ["GITHUB_REPOSITORY"])
    if module:
        change = prepare(GitHub(token=os.environ["GH_TOKEN"]), module, ref)
        tag = module_tag(module, ref)
    else:
        if ref != f"shell-v{VERSION}":
            raise ValueError("Release tag must match the Cargo workspace version")
        change = None
        tag = ref
    return repo, tag, change


def sign(key, repo, tag, flags):
    # Build from the reviewed publisher checkout. Never execute a binary
    # downloaded from an upstream build job or pass credentials to cargo.
    subprocess.run(["cargo", "build", "--locked", "-p", "xtask"], check=True)
    signer = CARGO / "debug/xtask"
    env = dict(os.environ, INDEX_SIGNING_KEY=key)
    env.pop("GH_TOKEN", None)
    subprocess.run([signer, "release-index", "--repo", repo, "--tag", tag, *flags],
                   check=True, env=env)


def validate_and_commit(tag, staged):
    subprocess.run(["cargo", "test", "--locked", "-p", "module-manager"], check=True)
    files = upload_files(True)
    git("add", "--", *(path.relative_to(ROOT) for path in staged))
    git("diff", "--cached", "--check")
    git(*channel.BOT, "commit", "-m", f"Release {tag} and update the signed module catalog")
    return files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ref")
    parser.add_argument("--module", choices=pins())
    args = parser.parse_args()
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Use the local signing tests to exercise publication outside Actions.")
    # Strip the secret before invoking cargo, git, gh or tests. Only the
    # already-compiled signing helper receives it.
    key = os.environ.pop("INDEX_SIGNING_KEY", "")
    if args.module and not key:
        print("No index key. Retaining the verified workflow artifacts and leaving the pin unchanged.")
        return
    repo, tag, change = configuration(args.module, args.ref)
    commit = os.environ["GITHUB_SHA"]
    if not key:
        print("No index key. Publishing installer files without changing the trusted index.")
        upload(repo, tag, upload_files(False), commit, True)
        return

    if not os.environ.get("CUTROOM_INDEX_PUBLIC_KEY"):
        raise ValueError("Set the release public key before signing the index")
    from contextlib import nullcontext
    from upstream import proposed_pin
    previous = DIST / "previous"
    parent = channel.previous(previous)
    flags = ["--module", args.module] if args.module else []
    if parent:
        flags.extend(["--previous", previous])
    with proposed_pin(change) if change else nullcontext():
        sign(key, repo, tag, flags)
    with promotion(change) as staged:
        files = validate_and_commit(tag, staged)
        upload(repo, tag, files, commit, not args.module)
        channel.promote(parent, "Publish " + tag, os.environ["DEFAULT_BRANCH"])


if __name__ == "__main__":
    main()
