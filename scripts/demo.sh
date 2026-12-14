#!/usr/bin/env bash
# Live demo of seam-mcp: catches the seeded cross-boundary bugs in
# examples/broken-fullstack via `verify`, shows the PostToolUse hook warning
# on a breaking edit, and shows the hook staying silent on a clean repo.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FIXTURE="$ROOT/examples/broken-fullstack"
BIN="$ROOT/scripts/run-seam.sh"

echo "== 1. one-shot verify on the seeded broken fixture =="
"$BIN" verify --root "$FIXTURE" || true

echo
echo "== 2. PostToolUse hook on a BREAKING edit (frontend now fetches a route the backend never defined) =="
cp "$FIXTURE/frontend/src/api.ts" "$FIXTURE/frontend/src/api.ts.bak"
cleanup() {
  mv "$FIXTURE/frontend/src/api.ts.bak" "$FIXTURE/frontend/src/api.ts" 2>/dev/null || true
  rm -rf "$FIXTURE/.seam" "$CLEAN_DIR"
}
trap cleanup EXIT
sed -i 's#fetch(`/api/orders/#fetch(`/api/legacy-orders/#' "$FIXTURE/frontend/src/api.ts"
printf '%s\n' '{"cwd":"'"$FIXTURE"'","tool_input":{"file_path":"'"$FIXTURE"'/frontend/src/api.ts"}}' \
  | "$BIN" hook-post-edit || true
mv "$FIXTURE/frontend/src/api.ts.bak" "$FIXTURE/frontend/src/api.ts"

echo
echo "== 3. hook is SILENT (no output, exit 0) on a clean repo =="
CLEAN_DIR="$(mktemp -d)"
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
