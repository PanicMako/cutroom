"""Clone exactly the upstream releases in the module lockfile. Never reset user checkouts."""
import concurrent.futures
import pathlib
import subprocess
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[1]

def fetch(pin):
    directory = ROOT / "third_party" / pin["repo"].split("/")[-1]
    if not directory.exists():
        subprocess.run(["git", "clone", "--depth=1", "--branch", pin["tag"],
                        "https://github.com/" + pin["repo"] + ".git", directory], check=True)
    for ref in ("HEAD", "refs/tags/" + pin["tag"] + "^{commit}"):
        result = subprocess.check_output(["git", "-C", directory, "rev-parse", ref], text=True)
        if result.strip() != pin["commit"]:
            raise RuntimeError(f"Pin mismatch in {directory}. Move the checkout aside and retry.")
    print(pin["repo"], pin["tag"], pin["commit"], flush=True)

if __name__ == "__main__":
    with (ROOT / "modules/index.toml").open("rb") as source:
        modules = tomllib.load(source)["modules"]
    with concurrent.futures.ThreadPoolExecutor(4) as workers:
        list(workers.map(fetch, modules.values()))
