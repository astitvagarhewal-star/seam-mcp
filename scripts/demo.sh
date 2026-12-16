#!/usr/bin/env bash
# Live demo of seam-mcp: catches the seeded cross-boundary bugs in
# examples/broken-fullstack via `verify`, shows the PostToolUse hook warning
# on a breaking edit, and shows the hook staying silent on a clean repo.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FIXTURE="$ROOT/examples/broken-fullstack"
BIN="$ROOT/scripts/run-seam.sh"

# Work on a throwaway copy so the checked-in fixture is never modified and the
# demo is safe to run repeatedly or in parallel with tests/readers.
WORK="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK"
}
trap cleanup EXIT
cp -R "$FIXTURE/." "$WORK/"
rm -rf "$WORK/.seam"

echo "== 1. one-shot verify on the seeded broken fixture =="
"$BIN" verify --root "$WORK" || true

echo
echo "== 2. PostToolUse hook on a BREAKING edit (frontend now fetches a route the backend never defined) =="
API_TS="$WORK/frontend/src/api.ts"
cp "$API_TS" "$API_TS.bak"
TMP_TS="$WORK/frontend/src/api.ts.tmp"
# POSIX sed to a temp file instead of GNU-only `sed -i`.
sed 's#fetch(`/api/orders/#fetch(`/api/legacy-orders/#' "$API_TS" > "$TMP_TS"
mv "$TMP_TS" "$API_TS"
printf '%s\n' '{"cwd":"'"$WORK"'","tool_input":{"file_path":"'"$API_TS"'"}}' \
  | "$BIN" hook-post-edit || true
mv "$API_TS.bak" "$API_TS"

echo
echo "== 3. hook is SILENT (no output, exit 0) on a clean repo =="
CLEAN_DIR="$WORK/clean"
mkdir -p "$CLEAN_DIR/backend/src" "$CLEAN_DIR/frontend/src"
cat > "$CLEAN_DIR/backend/src/main.rs" <<'RS'
use axum::{routing::get, Json};
use serde::Serialize;

#[derive(Serialize)]
struct Ping { msg: String }

#[get("/api/ping")]
async fn ping() -> Json<Ping> { Json(Ping { msg: "ok".into() }) }

fn main() { let _ = get(ping); }
RS
cat > "$CLEAN_DIR/frontend/src/app.ts" <<'TS'
export interface Ping { msg: string }
export async function ping(): Promise<Ping> {
  const res = await fetch("/api/ping");
  return res.json();
}
TS
"$BIN" verify --root "$CLEAN_DIR" >/dev/null   # warm the index quietly
OUT="$(printf '%s\n' '{"cwd":"'"$CLEAN_DIR"'","tool_input":{"file_path":"'"$CLEAN_DIR"'/frontend/src/app.ts"}}' | "$BIN" hook-post-edit)"
echo "hook output: '${OUT}' (empty = clean)"
