#!/usr/bin/env bash
# Build the release binary and package it into dist/ for attaching to the
# GitHub release (e.g. v0.1.0): dist/seam-mcp-linux-x64.tar.gz
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${1:-0.1.0}"
TARGET="${2:-$(rustc -vV | sed -n 's/^host: //p')}"
SHORT="${TARGET%%-unknown-*}"          # e.g. x86_64-unknown-linux-gnu -> x86_64
OS="${TARGET##*-}"                     # e.g. linux-gnu -> gnu... derive below

case "$TARGET" in
  *-linux-*)  OS=linux ;;
  *-darwin*)  OS=macos ;;
  *-windows*) OS=windows ;;
  *)          OS="$TARGET" ;;
esac
ARCH="${TARGET%%-*}"
NAME="seam-mcp-${OS}-${ARCH}"

cargo build --release --manifest-path "$ROOT/Cargo.toml"
mkdir -p "$ROOT/dist"
cp "$ROOT/target/release/seam-mcp" "$ROOT/dist/$NAME"
chmod +x "$ROOT/dist/$NAME"
tar -czf "$ROOT/dist/$NAME.tar.gz" -C "$ROOT/dist" "$NAME"
rm "$ROOT/dist/$NAME"
echo "packaged: dist/$NAME.tar.gz  (attach to GitHub release v$VERSION)"
"$ROOT/dist/$NAME.tar.gz" --help >/dev/null 2>&1 || true
tar -xzf "$ROOT/dist/$NAME.tar.gz" -C /tmp && /tmp/$NAME --version && rm -f /tmp/$NAME
