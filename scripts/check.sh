#!/usr/bin/env bash
# Runs every check before a merge. GitHub Actions is off for this repository, so this is the CI.
#
#   scripts/check.sh          lint and tests of the backend, Rust server, gateway and frontend
#   scripts/check.sh --e2e    also plays a game in a browser against 3 hard bots
#
# Needs what scripts/dev.sh needs. Backend tests use Redis on localhost:6379, started here if absent,
# in database 14, so a game running in scripts/dev.sh (database 0) is left alone.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
step() { printf '\n== %s\n' "$1"; }

if ! redis-cli -p 6379 ping > /dev/null 2>&1; then
    redis-server --port 6379 --save '' --appendonly no --daemonize yes > /dev/null
fi

step backend
(cd "$root/backend" && .venv/bin/ruff check . && .venv/bin/python -m pytest -q --cov=app --cov-report=term --cov-fail-under=90)

step rust
# rustup installs into the home directory, which a non-login shell may not have on its PATH
export PATH="$HOME/.cargo/bin:$PATH"
export PYO3_PYTHON="$(realpath "$root/backend/.venv/bin/python")"
"$root/backend/.venv/bin/ruff" check --config "$root/backend/ruff.toml" "$root/server"
(cd "$root/server" && cargo fmt --check && cargo clippy -q --workspace --all-targets -- -D warnings && cargo test -q --release -p catan-rules -p catan-server -p catan-rules-wasm)
(cd "$root/server" && cargo build -q --release -p catan-server)
# The rules for the browser, where the target is installed (rustup target add wasm32-unknown-unknown)
if [ -d "$(rustc --print sysroot)/lib/rustlib/wasm32-unknown-unknown" ]; then
    (cd "$root/server" && cargo build -q --profile web --target wasm32-unknown-unknown -p catan-rules-wasm)
else
    echo "no wasm32-unknown-unknown target, skipping the browser build of the rules"
fi
# The same integration tests that ran on the FastAPI app above, now against the Rust server
(cd "$root/backend" && CATAN_SERVER=rust .venv/bin/python -m pytest -q tests/integration)
"$root/server/scripts/pymodule.sh"
# A short differential run against game.py; server/README.md has the long one
(cd "$root" && backend/.venv/bin/python server/difftest.py --games 6 --max-records 20)
# And against the C++ rules of catan-analysis-engine, when its Python module is built next to this repository
engine="${CATAN_ENGINE:-$root/../catan-analysis-engine}"
if compgen -G "$engine/build/python/python/cae_py*.so" > /dev/null; then
    (cd "$root" && CATAN_ENGINE="$engine" backend/.venv/bin/python server/difftest_cpp.py --games 400)
else
    echo "no cae_py in $engine/build/python, skipping the run against the C++ rules"
fi

step gateway
cd "$root/gateway"
unformatted="$(gofmt -l .)"
if [ -n "$unformatted" ]; then
    echo "not formatted: $unformatted" >&2
    exit 1
fi
go vet ./...
# The race detector needs cgo, which a bare WSL install may lack
if command -v gcc > /dev/null; then
    go test -race -count=2 ./...
else
    echo "no C compiler, testing without -race"
    go test -count=2 ./...
fi

step frontend
(cd "$root/frontend" && npm run lint && npm test && npm run build)

# Plays a whole game in a browser against 3 hard bots, with the given game server
end_to_end() {
    local server="$1"
    step "end-to-end ($server server)"
    # Ports of their own, so a running scripts/dev.sh is not disturbed
    export REDIS_PORT=6390 BACKEND_PORT=8190 GATEWAY_PORT=8191 FRONTEND_PORT=5190 BOT_DELAY_MS=150
    # The test player shares the game; its copy must not land among real human games
    export HUMAN_RECORDS_DIR="$root/.logs/check/records-human"
    rm -rf "$HUMAN_RECORDS_DIR"
    SERVER="$server" CATAN_LOGS="$root/.logs/check" "$root/scripts/dev.sh" > /dev/null 2>&1 &
    stack=$!
    trap 'kill $stack 2>/dev/null; wait $stack 2>/dev/null || true' EXIT
    until curl -fs --noproxy '*' -m 1 -o /dev/null "http://localhost:$FRONTEND_PORT/"; do
        kill -0 $stack 2>/dev/null || { echo "the stack did not start, see .logs/check" >&2; exit 1; }
        sleep 1
    done
    (cd "$root/e2e" && BASE_URL="http://localhost:$FRONTEND_PORT" PLAYERS=1 BOTS=3 BOT_LEVEL=hard npm test)
    shared=$(find "$HUMAN_RECORDS_DIR" -name '*.json.gz' 2>/dev/null | wc -l)
    [ "$shared" -eq 1 ] || { echo "expected 1 shared game in $HUMAN_RECORDS_DIR, found $shared" >&2; exit 1; }
    kill $stack 2>/dev/null; wait $stack 2>/dev/null || true
    trap - EXIT
}

if [ "${1:-}" = "--e2e" ]; then
    # The Rust server runs the game; the FastAPI app is checked against it by the
    # integration tests above, which run on both
    end_to_end rust
fi

printf '\nAll checks passed.\n'
