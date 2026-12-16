#!/usr/bin/env bash
# Capture seam-mcp's end-to-end demo output as text for brag/video-script and
# Remotion/FFmpeg captions. Does NOT render video.
#
# Optional: set SEAM_BIN_DIR=/path/to/dir containing seam-mcp to override the
# launcher's PATH resolution.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="$ROOT/brag/captures"
OUT_FILE="$OUT_DIR/demo.txt"
mkdir -p "$OUT_DIR"

if [ -n "${SEAM_BIN_DIR:-}" ]; then
  export PATH="$SEAM_BIN_DIR:$PATH"
fi

# Refuse to run if no binary is resolvable yet (don't auto-build silently).
if ! command -v seam-mcp >/dev/null 2>&1 \
  && [ ! -x "$ROOT/target/release/seam-mcp" ] \
  && [ ! -x "$ROOT/target/debug/seam-mcp" ]; then
  echo "capture-demo: no seam-mcp binary found; run: cargo build --release --workspace --locked" >&2
  exit 1
fi

bash "$ROOT/scripts/demo.sh" > "$OUT_FILE"
echo "captured demo output -> $OUT_FILE"
grep -E "mismatch\(es\)|cross-boundary contract|hook output:" "$OUT_FILE" || true
