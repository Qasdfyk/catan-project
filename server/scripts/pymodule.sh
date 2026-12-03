#!/usr/bin/env bash
# Builds the catan_rules Python module (rules-py) for the backend's Python and
# puts it in target/py, where difftest.py looks for it.
set -euo pipefail
server="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PYO3_PYTHON="$(realpath "$server/../backend/.venv/bin/python")"
cargo build --manifest-path "$server/Cargo.toml" -p catan-rules-py --release
mkdir -p "$server/target/py"
# Copy, then rename: a difftest still running keeps the old file it has loaded
cp "$server/target/release/libcatan_rules.so" "$server/target/py/catan_rules.so.new"
mv "$server/target/py/catan_rules.so.new" "$server/target/py/catan_rules.so"
