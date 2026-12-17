#!/usr/bin/env bash
# Convenience launcher for seam-mcp (used by scripts/demo.sh).
#
# The plugin itself invokes the `seam-mcp` binary directly (see .mcp.json and
# hooks/hooks.json) — this wrapper is NOT required. It resolves the binary as:
#   1. `seam-mcp` on PATH (release install / cargo install)
#   2. target/release/seam-mcp in this repo
#   3. target/debug/seam-mcp in this repo
# and exits 1 with an install hint if none is found (it never auto-builds).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

if command -v seam-mcp >/dev/null 2>&1; then
  BIN="seam-mcp"
elif [ -x "$TARGET_DIR/release/seam-mcp" ]; then
  BIN="$TARGET_DIR/release/seam-mcp"
elif [ -x "$TARGET_DIR/debug/seam-mcp" ]; then
  BIN="$TARGET_DIR/debug/seam-mcp"
else
  echo "seam-mcp: binary not found." >&2
  echo "  install: download a release binary and put it on PATH, or" >&2
  echo "           cargo install --path crates/seam-mcp, or build with:" >&2
  echo "           cargo build --release   (then this script finds ${TARGET_DIR}/release/seam-mcp)" >&2
  exit 1
fi

exec "$BIN" "$@"
