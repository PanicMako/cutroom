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
    cargo run --release -p cutroom-cli -- run --in fixtures/launch-demo --versions 5 --agent mock --out out/e2e
    cargo run -p xtask -- verify-outputs out/e2e
e2e-real-agent: fixtures
    cargo build --release -p mcp-hub
    cargo run --release -p cutroom-cli -- run --in fixtures/launch-demo --versions 5 --agent auto --out out/e2e-real
    cargo run -p xtask -- verify-outputs out/e2e-real
e2e-full: fixtures
    cargo run -p xtask -- e2e-full
ui-smoke: fixtures
    cargo run -p xtask -- ui-smoke
embed-check:
    cargo run -p xtask -- embed-check
module-e2e:
    cargo run -p xtask -- module-e2e
ci-local:
    cargo run -p xtask -- ci-local

# Python 3.11+ is used only for fetching third-party releases.
python := env("CUTROOM_PYTHON", "python3")
sources:
    {{python}} scripts/fetch-sources.py
cli-tools:
    {{python}} scripts/fetch-cli.py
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
