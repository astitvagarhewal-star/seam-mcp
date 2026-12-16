#!/usr/bin/env bash
# Build the release binary and package it into dist/ for attaching to the
# GitHub release (e.g. v0.1.0): dist/seam-mcp-linux-x64.tar.gz
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${1:-$(grep '^version = ' "$ROOT/Cargo.toml" | head -1 | sed 's/version = "\(.*\)"/\1/')}"
TARGET="${2:-$(rustc -vV | sed -n 's/^host: //p')}"
ARCH="${TARGET%%-*}"

case "${TARGET##*-}" in
  linux*)  OS=linux ;;
  darwin*) OS=macos ;;
  windows*) OS=windows ;;
  *)       OS="${TARGET##*-}" ;;
esac
NAME="seam-mcp-${OS}-${ARCH}"

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

cargo build --release --locked --manifest-path "$ROOT/Cargo.toml"
mkdir -p "$ROOT/dist"
cp "$TARGET_DIR/release/seam-mcp" "$ROOT/dist/$NAME"
mkdir -p "$ROOT/dist"
cp "$ROOT/target/release/seam-mcp" "$ROOT/dist/$NAME"
chmod +x "$ROOT/dist/$NAME"
tar -czf "$ROOT/dist/$NAME.tar.gz" -C "$ROOT/dist" "$NAME"
rm "$ROOT/dist/$NAME"
echo "packaged: dist/$NAME.tar.gz  (attach to GitHub release v$VERSION)"
# Smoke-check the packaged artifact in a temporary directory.
CHECK_DIR="$(mktemp -d)"
trap 'rm -rf "$CHECK_DIR"' EXIT
tar -xzf "$ROOT/dist/$NAME.tar.gz" -C "$CHECK_DIR"
"$CHECK_DIR/$NAME" --version
