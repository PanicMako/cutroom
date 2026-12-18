"""Run native acceptance twice and pair each real window with the design references.

The original PNGs, frame timings, text bounds and ownership probes stay under out/.
Install Pillow for the contact sheets. There is no browser or server dependency.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "out"
REVIEW = ROOT / "docs/screenshots/review"
SOURCES = REVIEW / "references"
SUITES = {"studio": "ui-smoke", "tools": "workspace-check",
          "session": "embed-check", "editors": "single-window-check", "store": "store-check",
          "connections": "acp-check", "setup": "acp-install-check", "chat": "chat-check"}
CHATS = {"codex": "Codex chat and approval", "claude": "Claude Code chat and approval"}
AGENTS = {"connections": "Installed providers and the ACP Registry",
          "setup": "Fresh installations with no global provider CLI", **CHATS}
LABELS = {"first": "First launch", "reopen": "Reopen", "studio": "Studio and application controls",
          "tools": "Quick tools", "session": "Session, recovery and document safety",
          "editors": "Full editor panes", "store": "Signed editor updates and recovery"}
REQUIRED = {
    **{provider: "chat-provider chat-draft chat-approval chat-edited" for provider in CHATS},
    "connections": """codex-connection claude-connection agent-registry registry-search
                      registry-empty registry-hidden registry-compact""",
    "setup": """first-agent agent-registry codex-package codex-installed codex-connection
                second-registry claude-package claude-installed claude-connection""",
    "store": "available release-offer progress cancelled updated rolled-back delete-sound removed reinstalled",
    "first": "first-run first-agent offline-choice bundled bundled-motion saved-appearance demo-ready",
    "reopen": "reopen playback recent-projects recent-open recent-empty",
    "studio": """welcome studio compact compact-animation menu-file menu-edit menu-window
                 menu-help menu-view shortcuts about choose-agent project-dock split-docks
                 wide-dock activity-dock reduced hidden-agent guide-drop guide-brief guide-versions
                 appearance compact-appearance compact-hindi compact-detect save-location
                 video motion photo sound vector animation modules manage compact-manage session-settings
                 delete-editor editor-removed editor-reinstalled editor-off editor-on
                 agent-store updates verified-updates indexing footage selected-take sources
                 sound-settings brief script inferred brand styles hooks hook-preview versions
                 chat-draft chat-approval chat-refused chat-multiline chat-pending chat-stopped
                 chat-edit-request chat-second chat-edited chat-undo chat-restored chat-cleared
                 compact-versions board-guard rendering review commented history mix export
                 exporting finished viewer-square viewer-tall viewer-wide viewer-post voice
                 consent draft edition save-template library locked needs disabled enabled""",
    "tools": """quick-video quick-motion quick-sound quick-photo quick-vector quick-animation
                cut-selection quick-trim quick-picture quick-levels quick-cover edit-guard
                graphic-guard small-tools light-tools""",
    "editors": "checking studio video motion photo sound vector animation resized restart recovered",
    "session": """host live-approval live-edited recovered unminimized documents transcript switch-guard quit-guard
                  close-session saved-session running-session quick-after-idle""",
}
MODALS = set("""Pending Checking Unsaved Revert Cuts Documents Sound Narration Exports Brand
                Styles Library Script Hooks Save Mix History Appearance Shortcuts Speech
                Projects Agents Store Needs About""".split())


def require(test, reason):
    if not test:
        raise ValueError(reason)


def run(suite, light):
    task = "acp-transport-check" if suite == "chat" else SUITES[suite]
    directory = OUT / SUITES[suite]
    before = set(directory.glob("run-*"))
    env = dict(os.environ, CUTROOM_NATIVE_TEST="1")
    env.pop("CUTROOM_REVIEW_LIGHT", None)
    if light:
        env["CUTROOM_REVIEW_LIGHT"] = "1"
    print(f"Running {task} in {'light' if light else 'dark'} mode", flush=True)
    options = {"connections": ["--native", "--registry"], "chat": ["--native"]}.get(suite, [])
    subprocess.run(["cargo", "xtask", task, *options], cwd=ROOT, env=env, check=True)
    after = set(directory.glob("run-*")) - before
    if suite == "chat":
        require(len(after) == len(CHATS), "Expected one new chat per adapter")
        result = {}
        for folder in after:
            agent = json.loads((folder / "smoke.json").read_text())["agent"]
            result[agent.removesuffix("-local-fixture")] = folder.name
        require(result.keys() == CHATS.keys(), "Missing a native adapter chat")
        return result
    require(len(after) == 1, f"{task} expected one fresh capture directory")
    return {suite: after.pop().name}


def collect(path, agents):
    runs = {}
    for mode in ["dark", "light"]:
        for suite in SUITES:
            if (suite in AGENTS or suite == "chat") != agents:
                continue
            for group, name in run(suite, mode == "light").items():
                runs.setdefault(group, {})[mode] = name
            path.write_text(json.dumps(runs, indent=2) + "\n")
    return runs


def load(folder, suite):
    report = json.loads((folder / "smoke.json").read_text())
    require(report["error"] is None, f"{folder.name} reported {report['error']}")
    shots = report["shots"]
    missing = set(REQUIRED[suite].split()) - set(shots)
    require(not missing, f"{suite} lacks captures for {sorted(missing)}")
    if suite == "studio":
        for key in ["index_frames_ms", "integration_cpu_ms"]:
            times = report[key]
            require(len(times) >= 3 and 0 < max(times) < 16, f"Frame budget exceeded for {key}")
        print(f"{folder.name} indexing CPU peak {max(report['integration_cpu_ms']):.3f} ms")
    for name, shot in shots.items():
        require(shot["native"] is True, f"{suite}/{name} has no native window handle")
        require(all(str(Path.home()) not in item["text"] for item in shot["labels"]),
                f"Home path in {name}")
        require((folder / f"{name}.png").is_file(), f"No PNG for {name}")
    if suite in CHATS:
        require(report["agent"] == f"{suite}-local-fixture", "Expected an isolated ACP fixture")
        for name, shot in shots.items():
            require(shot["agent_selection"] == report["agent"], f"Wrong provider at {name}")
            require(shot["agent_confirmed"] == (name != "chat-provider"), f"Unexpected consent at {name}")
        require(shots["chat-provider"]["modal"] == "Agents", "Missing provider choice")
        require("4.00–4.50 s" in shots["chat-approval"]["chat_approval"], "Missing timing")
        tools = ["summary", "get_brief", "get_plan", "validate_plan", "write_plan", "get_plan"]
        require(shots["chat-edited"]["chat_tools"] == [[name, True] for name in tools], "Incomplete chat edit")
        return shots
    if suite in AGENTS:
        selected = {name: shots[name] for name in REQUIRED[suite].split()}
        for name, shot in selected.items():
            require(shot["agent_confirmed"] is False, f"Unexpected consent at {suite}/{name}")
            require(shot["modal"] == "Agents", f"Missing picker at {suite}/{name}")
        return selected
    return shots


def image_at(path, width, height, mask=None):
    with Image.open(path) as source:
        image = source.convert("RGB")
    if mask:
        # The original GPU readback and the application's pixels stay intact.
        ImageDraw.Draw(image).rectangle(mask, fill="#08090a")
    image.thumbnail((width, height), Image.Resampling.LANCZOS)
    return image


def exclusion(suite, data):
    """Omit the upstream mark and the Video status text containing absolute paths."""
    if not data["pane_pixels"] or not data["full"]:
        return None
    x, y, right, bottom = data["pane_pixels"]
    scale = data["scale"]
    if suite == "session" and data["tab"] == 1:
        return [x, bottom - round(20 * scale), right - 1, bottom - 1]
    if data["tab"] == 2:
        return [x, y + round(27 * scale), x + round(40 * scale), y + round(60 * scale)]
    return None


def title(value):
    if value.startswith("affinity-"):
        return value.replace("-", " ").title()
    descriptive = {
        "light": "Switch color mode", "light-tools": "Switch color mode in Quick tools",
        "simple": "Simple mode", "compact-hindi": "Choose Hindi",
        "viewer-post": "Publishing copy", "compact-detect": "Detect speech language",
        "quick-svg": "Export SVG", "quick-revised-cover": "Revised cover",
    }
    if value in descriptive:
        return descriptive[value]
    return value.replace("-", " ").capitalize()


def sources_for(suite, name, metadata):
    family = ["video", "video", "motion", "photo", "sound", "vector", "animation"][metadata["tab"]]
    if suite in AGENTS:
        return "affinity-publisher", "photo"
    if suite == "store":
        return "affinity-publisher", "sound"
    if family == "video":
        if name in {"brand", "styles", "selected-take"}:
            family = "photo"
        elif name in {"sound-settings", "voice", "consent", "voice-reset", "edition"}:
            family = "sound"
        elif name in {"hooks", "hook-preview"}:
            family = "motion"
    if name.startswith(("viewer", "export", "finished", "voice", "edition", "draft")):
        return "affinity-export", family
    if "dock" in name or name in {"appearance", "shortcuts", "guide-drop"}:
        return "affinity-publisher", family
    if family == "photo" or name in {"brand", "styles", "footage", "selected-take"}:
        return "affinity-photo", family
    if suite in {"tools", "editors"} or family == "vector":
        return "affinity-designer", family
    return "affinity-switcher", family


def write_pair(folder, suite, name, samples, fonts):
    samples.sort(key=lambda p: p[0]["light"])
    (dark, a), (light, b) = samples
    require(not dark["light"] and light["light"], f"Mode mismatch at {suite}/{name}")
    require((dark["step"], dark["tab"], dark["accent"]) ==
            (light["step"], light["tab"], light["accent"]), f"State mismatch at {suite}/{name}")
    aff, family = sources_for(suite, name, dark)
    left = image_at(a, 1080, 736, exclusion(suite, dark))
    right = image_at(b, 1080, 736, exclusion(suite, light))
    require(left.size == right.size, f"Geometry changed between modes at {suite}/{name}")
    w, h = left.size
    pad, top, ref_w = 12, 44, 522
    sheet = Image.new("RGB", (2*w + ref_w + 4*pad, h + top + pad), "#141518")
    pen = ImageDraw.Draw(sheet)
    for i, (label, source) in enumerate([("Dark", left), ("Light", right)]):
        x = pad + i * (w + pad)
        pen.text((x, 11), f"{title(name)}   /   {label}", fill="#eef0f3", font=fonts[0])
        sheet.paste(source, (x, top))
    x = 2 * (w + pad) + pad
    pen.text((x, 11), "Reference excerpts", fill="#eef0f3", font=fonts[0])
    # Preserve the original aspect ratios of both reference sources.
    secondary = image_at(SOURCES / f"{family}.webp", ref_w, int(h * .51))
    lower = top + h - secondary.height
    sheet.paste(secondary, (x, lower))
    pen.text((x, lower - 25), f"{family.title()}   /   native editor", fill="#c5cad3", font=fonts[1])
    available = lower - top - 67
    primary = image_at(SOURCES / f"{aff}.webp", ref_w, available)
    pen.text((x, top), title(aff), fill="#c5cad3", font=fonts[1])
    sheet.paste(primary, (x, top + 24))
    if primary.width < ref_w * .66:
        counterpart = "affinity-publisher" if aff != "affinity-publisher" else "affinity-photo"
        offset = max(primary.width, round(pen.textlength(title(aff), font=fonts[1]))) + 20
        other = image_at(SOURCES / f"{counterpart}.webp", ref_w-offset, available)
        start = x + offset
        pen.text((start, top), title(counterpart), fill="#c5cad3", font=fonts[1])
        sheet.paste(other, (start, top + 24))
    else:
        extra = "affinity-designer" if aff == "affinity-switcher" else "affinity-switcher"
        remaining = available - primary.height - 38
        if remaining >= 40:
            other = image_at(SOURCES / f"{extra}.webp", ref_w, remaining)
            y = top + 32 + primary.height
            pen.text((x, y), title(extra), fill="#c5cad3", font=fonts[1])
            sheet.paste(other, (x, y+23))
    file = folder / f"{suite}-{name}.webp"
    sheet.save(file, quality=89, method=4)
    return file.name, aff, family


def build(runs, agents=False):
    font = ROOT / "assets/fonts/Interface-Semibold.ttf"
    fonts = [ImageFont.truetype(str(font), n) for n in (17, 14)]
    output = REVIEW / "acp" if agents else REVIEW
    folder = output / "pairs"
    folder.mkdir(parents=True, exist_ok=True)
    notes = ["# Native review index", "",
             "Each plate pairs two full-window GPU readbacks with the design references. "
             "Open a plate at its original size to inspect the toolbar, dock and working area. "
             "The shell switches modes. Each embedded editor retains its own appearance.", "",
             "The plates mask the Motion product mark and the Video session status text "
             "which can include the tester’s home folder. The unmodified PNGs and smoke reports "
             "stay in the local run directories. [Source notes](../../DESIGN.md) document the "
             "reference excerpts and [review notes](README.md) describe the changes.", ""]
    if agents:
        notes = ["# Agent setup and chat in both color modes", "",
                 "Each pair shows the real picker with the panel and typography "
                 "[references](../../../DESIGN.md). The first group checks the installed adapters. "
                 "The second uses a new profile and installs both providers from the registry. "
                 "Neither setup check confirms a provider or sends a prompt.", "",
                 "The chat checks select each real adapter in an isolated profile. Local responses "
                 "request a 4.00–4.50 s title on the sample cut. Each session checks the proposed "
                 "change, clicks **Allow once** and verifies all six tool results and the saved storyboard. "
                 "No live model participated. [Back to review notes](../README.md).", ""]
    manifest = {}
    dialogs = {False: set(), True: set()}
    for suite, heading in (AGENTS if agents else LABELS).items():
        parent = "studio" if suite in ("first", "reopen") else suite
        sub = {"first": "defaults", "reopen": "defaults/reopen"}.get(suite, "")
        source = SUITES["chat" if parent in CHATS else parent]
        dirs = [OUT / source / runs[parent][key] / sub for key in ("dark", "light")]
        reports = [load(path, suite) for path in dirs]
        require(reports[0].keys() == reports[1].keys(), f"Different screen lists in {suite}")
        notes += [f"## {heading}", "", "| Screen | Reference | Native tool |", "|---|---|---|"]
        for name in sorted(reports[0]):
            shots = [(r[name], path / f"{name}.png") for r, path in zip(reports, dirs)]
            for shot, _ in shots:
                if shot["modal"]:
                    dialogs[shot["light"]].add(shot["modal"].split("(")[0])
            file, aff, family = write_pair(folder, suite, name, shots, fonts)
            notes.append(f"| [{title(name)}](pairs/{file}) | {title(aff)} | {family.title()} |")
            manifest[file] = {("light" if data["light"] else "dark"): {
                "capture": str(path.relative_to(OUT)), "scale": data["scale"],
                "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                "excluded_pixels": exclusion(suite, data),
            } for data, path in shots}
        notes.append("")
        print(f"{heading} · {len(reports[0])} pairs", flush=True)
    expected = {"Agents"} if agents else MODALS
    for light, seen in dialogs.items():
        require(not expected - seen, f"Missing dialogs with light={light}: {sorted(expected-seen)}")
    print(f"Verified {len(expected)} dialog types in each mode")
    (output / "INDEX.md").write_text("\n".join(notes))
    (output / "captures.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"Verified {len(manifest)*2} native screenshots in {len(manifest)} pairs")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--existing", type=Path, help="Rebuild plates from a completed run list")
    parser.add_argument("--agents", action="store_true",
                        help="Build the separate ACP review using installed adapters, Node.js and the live registry")
    args = parser.parse_args()
    path = OUT / "redesign" / ("acp-runs.json" if args.agents else "native-runs.json")
    path.parent.mkdir(parents=True, exist_ok=True)
    runs = json.loads(args.existing.read_text()) if args.existing else collect(path, args.agents)
    build(runs, args.agents)


if __name__ == "__main__":
    main()
