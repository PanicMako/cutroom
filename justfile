set windows-shell := ["bash", "-cu"]

build:
    cargo build --release --workspace
test: fixtures
    cargo test --workspace
lint:
    cargo fmt --check && cargo clippy --workspace -- -D warnings && actionlint
fixtures:
    cargo run -p xtask -- make-fixtures
e2e: fixtures
    cargo build --release -p mcp-hub -p mock-agent
    cargo run --release -p cutroom-cli --features test-agent -- run --in fixtures/launch-demo --versions 5 --agent mock --out out/e2e
    cargo run -p xtask -- verify-outputs out/e2e
e2e-real-agent agent="auto" output="out/e2e-real": fixtures
    cargo build --release -p mcp-hub
    cargo run --release -p cutroom-cli -- run --in fixtures/launch-demo --versions 5 --agent {{quote(agent)}} --out {{quote(output)}}
    cargo run -p xtask -- verify-outputs {{quote(output)}}
    cargo run -p xtask -- verify-authorship {{quote(output)}}
chat-check: fixtures
    cargo build --release -p mcp-hub -p mock-agent
    cargo run -p xtask -- chat-check
acp-check:
    cargo run -p xtask -- acp-check
acp-tools-check:
    cargo build --release -p mcp-hub
    cargo run -p xtask -- acp-check --tools
acp-ui-check: fixtures
    cargo run -p xtask -- acp-check --native
acp-setup-check: fixtures
    cargo run -p xtask -- acp-check --native --registry
acp-install-check: fixtures
    cargo run -p xtask -- acp-install-check
acp-registry-check cli="dist/Cutroom.app/Contents/MacOS/cutroom-cli":
    cargo xtask acp-registry-check {{quote(cli)}}
acp-transport-check *options: fixtures
    cargo build --locked --release -p mcp-hub
    CUTROOM_PYTHON="{{python}}" cargo xtask acp-transport-check {{options}}
real-chat-check agent="auto": fixtures
    cargo build --release -p mcp-hub
    cargo run -p xtask -- chat-check --real --agent {{quote(agent)}}
e2e-full: fixtures
    cargo build --release -p mcp-hub -p mock-agent
    cargo run -p xtask -- e2e-full
    cargo run -p xtask -- verify-outputs out/e2e-full
ui-smoke: fixtures
    cargo run -p xtask -- ui-smoke
embed-check: fixtures
    cargo run -p xtask -- embed-check
single-window-check: fixtures
    cargo run -p xtask -- single-window-check
edit-check: fixtures
    cargo run -p xtask -- edit-check
module-e2e: fixtures
    cargo build --release -p mock-agent
    cargo run -p xtask -- module-e2e
ci-local:
    CUTROOM_PYTHON="{{python}}" cargo run -p xtask -- ci-local

# Python 3.11+ provisions pinned dependencies. Prefer a recent interpreter
# when a version manager also exposes an older python3.
python := env("CUTROOM_PYTHON", `command -v python3.13 || command -v python3.12 || command -v python3.11 || echo python3`)
sources:
    "{{python}}" scripts/fetch-sources.py
cli-tools:
    "{{python}}" scripts/fetch-cli.py
contracts:
    cargo test -p craft-adapter -- --include-ignored
index-test: fixtures
    cargo test -p media-brain
style-test: fixtures
    cargo test -p style-lib
planner-test: fixtures
    cargo test -p planner
agent-test:
    cargo test -p acp-client -p mcp-hub


desktop *ids:
    "{{python}}" scripts/build-desktop.py {{ids}}
patch-check:
    "{{python}}" scripts/build-desktop.py --check

# Explicit extra diagnostic. Requires the six patched native desktops.
editor-probes:
    @for id in 0 1 2 3 4 5; do cargo run -p craft-host --example inspect -- "$id" || exit 1; done

watch-test:
    cd scripts && "{{python}}" -m unittest discover -s tests -v
watch-check:
    "{{python}}" scripts/check_watcher.py
media-tools:
    bash scripts/build-media-tools.sh
package *options: build fixtures
    "{{python}}" scripts/package.py {{options}}
package-offline *options: fixtures
    "{{python}}" scripts/package_offline.py {{options}}

workspace-check: fixtures
    cargo run -p xtask -- workspace-check

# Requires the patched desktop editors, an active desktop and Pillow.
design-check: fixtures
    python3 scripts/review-ui.py

watch-matrix-check:
    "{{python}}" scripts/check_weekly.py

store-check:
    cargo xtask store-check

updater-check:
    cargo test -p module-manager --locked self_update -- --nocapture

package-local *options: fixtures
    "{{python}}" scripts/package_offline.py --separate {{options}}
