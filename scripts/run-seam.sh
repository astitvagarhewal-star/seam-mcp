#!/usr/bin/env bash
# Portable launcher for seam-mcp: uses the prebuilt release binary when present,
# then the debug binary, and finally falls back to building with cargo.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [ -x "$ROOT/target/release/seam-mcp" ]; then
  BIN="$ROOT/target/release/seam-mcp"
elif [ -x "$ROOT/target/debug/seam-mcp" ]; then
  BIN="$ROOT/target/debug/seam-mcp"
else
  cargo build --release --manifest-path "$ROOT/Cargo.toml" >&2
  BIN="$ROOT/target/release/seam-mcp"
fi

exec "$BIN" "$@"
