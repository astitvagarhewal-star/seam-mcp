# Terminal Demo Capture Commands

All commands are run from the repository root. The demo uses
`examples/broken-fullstack` (copied to a temp directory by `scripts/demo.sh`, so
the checked-in fixture is never modified).

## Prerequisites

`scripts/run-seam.sh` does not auto-build. Build the binary once:

```bash
cargo build --release --workspace --locked
```

Verify the binary resolves (PATH → `target/release` → `target/debug`):

```bash
scripts/run-seam.sh verify --root examples/broken-fullstack
```

Expected: **8 mismatches** — 4 errors (`FIELD_REMOVED`, `MISSING_ENDPOINT`,
`MISSING_ENV_KEY`, `SCHEMA_COLUMN_DRIFT`) and 4 `ORPHAN_ENV_VAR` warnings.

## 1. Capture the full demo as text (stable, no TTY required)

```bash
mkdir -p brag/captures
bash scripts/demo.sh | tee brag/captures/demo.txt
```

Or use the helper:

```bash
bash brag/capture-demo.sh
# writes brag/captures/demo.txt and prints a short summary
```

Expected beats in the output:

1. `seam-mcp: 8 mismatch(es)` with the 4 seeded errors + 4 orphan-env warnings.
2. Breaking-edit hook warning:
   `⚠ seam-mcp: 3 cross-boundary contract(s) broken by this edit`
   including `FIELD_REMOVED` and the new `GET /api/legacy-orders/*` endpoint.
3. Clean-repo hook check: `hook output: '' (empty = clean)`.

## 2. Capture a visual terminal recording (optional, for FFmpeg composition)

Pick one recorder; all are optional and should only be run when you are ready
to render.

### Option A — `asciinema` + `agg`

```bash
mkdir -p brag/captures
asciinema rec brag/captures/demo.cast \
  -c "COLUMNS=100 LINES=32 bash scripts/demo.sh" --overwrite
agg brag/captures/demo.cast brag/captures/demo.mp4
```

### Option B — `script` (util-linux) + `asciinema`/`agg`

```bash
script -q -c "COLUMNS=100 LINES=32 bash scripts/demo.sh" brag/captures/demo.typescript
# Convert with your preferred terminal renderer, or record the PTY with asciinema above.
```

### Option C — screen recorder

Record a 100×32 terminal window (dark theme `#0d1117`) while running:

```bash
bash scripts/demo.sh
```

Save as `brag/captures/demo.mp4` (1920×1080 or 1600×900, 30fps).

## 3. Optional MCP/tool close-up shots

```bash
# One-shot JSON output for tool-flow callouts
./target/release/seam-mcp verify --root examples/broken-fullstack --json

# Trace blast radius for the dropped column
# (paste into an MCP client, or use the CLI JSON verify above for the terminal shot)
```

Keep captures in `brag/captures/`; that directory is generated output and should
not be committed as large binaries if you only need the text log.
