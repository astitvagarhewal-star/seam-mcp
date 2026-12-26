#!/usr/bin/env bash
# Build the release binary and package it into dist/ for attaching to the
# GitHub release (e.g. v0.2.0): dist/seam-mcp-<os>-<arch>.tar.gz
# plus a matching .sha256 file. Archive names match .github/workflows/release.yml.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HOST_TARGET="$(rustc -vV | sed -n 's/^host: //p')"
VERSION="${1:-$(grep '^version = ' "$ROOT/Cargo.toml" | head -1 | sed 's/version = "\(.*\)"/\1/')}"
TARGET="${2:-$HOST_TARGET}"

case "${TARGET}" in
  *-linux-*)  OS=linux ;;
  *-darwin*)  OS=macos ;;
  *-windows*) OS=windows ;;
  *)          OS="${TARGET##*-}" ;;
esac

case "${TARGET%%-*}" in
  x86_64)   ARCH=x64 ;;
  aarch64)  ARCH=arm64 ;;
  *)        ARCH="${TARGET%%-*}" ;;
esac

NAME="seam-mcp-${OS}-${ARCH}"
EXT=""
if [ "$OS" = "windows" ]; then EXT=".exe"; fi

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

if [ "$TARGET" = "$HOST_TARGET" ]; then
  cargo build --release --locked --manifest-path "$ROOT/Cargo.toml"
  BIN="$TARGET_DIR/release/seam-mcp${EXT}"
else
  cargo build --release --locked --manifest-path "$ROOT/Cargo.toml" --target "$TARGET"
  BIN="$TARGET_DIR/$TARGET/release/seam-mcp${EXT}"
fi

mkdir -p "$ROOT/dist"
cp "$BIN" "$ROOT/dist/$NAME$EXT"
if [ -z "$EXT" ]; then chmod +x "$ROOT/dist/$NAME"; fi
tar -czf "$ROOT/dist/$NAME.tar.gz" -C "$ROOT/dist" "$NAME$EXT"
rm "$ROOT/dist/$NAME$EXT"

if command -v sha256sum >/dev/null 2>&1; then
  (cd "$ROOT/dist" && sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256")
else
  (cd "$ROOT/dist" && shasum -a 256 "$NAME.tar.gz" > "$NAME.tar.gz.sha256")
fi

echo "packaged: dist/$NAME.tar.gz (+ .sha256)  (attach to GitHub release v$VERSION)"
# Smoke-check the packaged artifact in a temporary directory.
CHECK_DIR="$(mktemp -d)"
trap 'rm -rf "$CHECK_DIR"' EXIT
tar -xzf "$ROOT/dist/$NAME.tar.gz" -C "$CHECK_DIR"
"$CHECK_DIR/$NAME$EXT" --version
