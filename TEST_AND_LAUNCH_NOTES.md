# Test & Launch Notes — seam-mcp

Autonomous 5-phase pass (tests → docs/scripts → `/brag` launch kit → validation).
All Cargo commands used the isolated target dir:

```bash
CARGO_TARGET_DIR=/tmp/seam-target-gemini \
CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
cargo test --workspace --no-fail-fast
```

No `crates/**/src/**` files were modified by this pass (the concurrent `src/`
hardening changes in the working tree are from the parallel agent).

## 1. Test expansion summary

| Test file | Added coverage |
| :--- | :--- |
| `crates/seam-core/tests/canonical_type.rs` | `sql_and_prisma_column_types_normalize_for_drift_checks` (SQL constraints/defaults, `NUMERIC(10,2)`, `TEXT[]`, Prisma scalar spellings); `cross_language_primitive_matrix_agrees` (Rust/TS/Python/Go/SQL scalar matrix). 8 tests total. |
| `crates/seam-core/tests/extractors.rs` | `sql_migration_drop_column_breaks_queries_across_languages` (dropped `users.name` flagged across Rust `sqlx!`, Python `execute`, TS `db.query`; live `users.email` clean; migration is producer); `sql_migration_column_types_and_model_type_drift` (DDL types + Rust/Python vs TS DTO `TYPE_MISMATCH`, unchanged column clean); `missing_env_vars_cross_language_vs_env_example` (TS/Rust/Python/Go reads vs `.env.example`, defined key clean, unread key orphan warning); `snake_case_prisma_column_matches_camel_case_ts_without_false_positive` (snake↔camel match allowed, `avatarURL` still drift). 16 tests total. |
| `crates/seam-mcp/tests/hardening.rs` | `path_traversal_variants_and_symlink_directories_are_rejected` (`sub/../../`, absolute paths, `/` and `\` traversal in `verify --paths`, symlinked directory outside root skipped by index + hook); `malformed_utf8_binary_files_and_deep_dirs_are_safe` (invalid UTF-8, binary SQL/PNG, 40-level nested dir; stable re-index, no panic); `hook_command_handles_oversized_and_malformed_stdin` (>1 MiB and non-JSON stdin → exit 0, empty stdout); `hook_command_invalid_utf8_stdin_exits_zero` (exposes src bug below). 9 tests total. |
| `crates/seam-mcp/tests/integration.rs` | `mcp_end_to_end_index_diff_verify_flow`: cold fixture copy (no `.seam/`), MCP stdio `verify_seams` creates `.seam/seam.db` and returns exactly the 4 seeded errors, `find_dead_contracts` (unused route), `trace_seam` (`/api/orders` producers+consumers), `seam_map` route totals, and `verify_seams` with `paths: ["../outside"]` rejected as JSON-RPC error mentioning workspace root. 6 tests total. |
| `crates/seam-mcp/tests/perf_gate.rs` | Added adversarial noise phase to the existing sequential `perf_gate` test: malformed-UTF-8 TS + binary SQL + 32-level deep dir; logs cold/warm timings and (release-only) asserts warm verify < 50 ms. |

### Final test run (debug, isolated target dir)

```
seam-mcp hardening:   8 passed, 1 failed  (hook_command_invalid_utf8_stdin_exits_zero — src bug below)
seam-mcp integration: 6 passed
seam-mcp perf_gate:   1 passed
seam-core canonical_type: 8 passed
seam-core extractors: 16 passed
TOTAL: 39 passed, 1 failed
```

Debug perf-gate info: warm verify 11.9 ms, cold start 11.8 ms, hook 7.4 ms,
peak RSS 12.6 MB; adversarial noise cold index 852 ms, warm verify 24.8 ms.
Release perf gate (`--release --locked`) was not re-run in this pass because of
the `/tmp` quota constraint; the release assertion thresholds are unchanged
except the new 50 ms adversarial warm-verify budget.

### Fixture / demo oracle preserved

`PATH="/tmp/seam-target-gemini/debug:$PATH" bash scripts/demo.sh` exits 0 and
still reports exactly **4 errors + 4 `ORPHAN_ENV_VAR` warnings** on
`examples/broken-fullstack`:

- `FIELD_REMOVED` — `OrderResponse.totalAmount` (`backend/src/models.rs:4` ↔ `frontend/src/api.ts:8`)
- `MISSING_ENDPOINT` — `DELETE /api/orders/*` (`frontend/src/api.ts:19`)
- `MISSING_ENV_KEY` — `API_KEY` (`backend/src/main.rs:14`)
- `SCHEMA_COLUMN_DRIFT` — `users.name` (`migrations/002_drop_name.sql:2` ↔ `backend/src/db.rs:3`)
- Plus 4 `ORPHAN_ENV_VAR` warnings (`LEGACY_FEATURE_FLAG`, `POSTGRES_USER`, `POSTGRES_PASSWORD`, `POSTGRES_DB`)

The breaking-edit hook beat reports `3 cross-boundary contract(s) broken by this edit`
(`FIELD_REMOVED totalAmount`, `GET /api/legacy-orders/*`, `DELETE /api/orders/*`),
and the clean-repo hook beat prints `hook output: '' (empty = clean)`.

## 2. `src/` bug found (not edited — parallel agent owns `src/`)

### Bug: `hook-post-edit` exits non-zero on invalid UTF-8 stdin

- **Test:** `crates/seam-mcp/tests/hardening.rs:431`
  (`hook_command_invalid_utf8_stdin_exits_zero`)
- **Contract:** `AGENTS.md` / hook docs promise the hook always exits 0 and
  keeps stdout empty, with errors on stderr only.
- **Source location:** `crates/seam-mcp/src/hook.rs:33-36` — `run_hook_post_edit`
  reads stdin into a `String` via `std::io::Read::read_to_string(...)?` and
  propagates the `InvalidData` error to `main`.
- **Reproduction:**

  ```bash
  T=$(mktemp -d)
  printf 'not json \377\376' | seam-mcp hook-post-edit >"$T/out" 2>"$T/err"
  echo "exit=$? stdout_bytes=$(wc -c <"$T/out")"
  cat "$T/err"
  ```

  Actual: `exit=1`, `stdout_bytes=0`, stderr `Error: stream did not contain valid UTF-8`.
  Expected: `exit=0`, stdout empty.
- **Suggested fix (for `src/` owner):** read up to 1 MiB into `Vec<u8>` and
  convert with `String::from_utf8_lossy` (or handle the error inside
  `run_hook_post_edit` by logging to stderr and returning `Ok(())`), so parse
  failures stay inside `handle_payload` and the process exits 0.

### Historical note on the externally added Prisma test

Earlier in this pass `prisma_ts_field_mapping_snake_camel_case`
(`crates/seam-core/tests/extractors.rs`, then ~line 443) failed because
`diff.rs::check_fields` hit `let Some(ps) = structs... else { continue; }`
before the Prisma fallback when no backend struct existed. During this pass
the parallel `src/` agent implemented Prisma↔TS snake/camel mapping, and the
test now **passes**. Its test was left intact and extended with a matching
snake/camel no-false-positive test.

### Formatting note

`cargo fmt --all -- --check` still reports formatting diffs in
`crates/seam-core/src/diff.rs` (lines ~196, ~206, ~380) from the parallel
`src/` edits. All five test files owned by this pass were formatted with
`rustfmt --edition 2021`.

## 3. Scripts validated and fixed

- `scripts/demo.sh`
  - Now copies `examples/broken-fullstack` to a temp workdir (`mktemp -d`) and
    removes `.seam` there, so the checked-in fixture is never modified and
    parallel runs/tests are safe.
  - Replaced GNU-only `sed -i` with POSIX `sed` to a temp file + `mv` (macOS
    compatible).
  - Removed the broken cleanup trap reference to unset `CLEAN_DIR`; a single
    `cleanup` trap removes the temp workspace.
  - Validated: `bash -n` passes; full run exits 0 and produces all 3 beats.
- `scripts/package-release.sh`
  - Removed unused `SHORT` variable.
  - Removed the bogus attempt to execute the `.tar.gz` (`"$ROOT/dist/$NAME.tar.gz" --help`).
  - Smoke-check now extracts into a `mktemp -d` directory with a cleanup trap
    and runs `--version` (no hardcoded `/tmp/$NAME` collision/cleanup risk).
  - `bash -n` passes.
- `scripts/run-seam.sh` — reviewed; unchanged (PATH → release → debug resolution,
  no auto-build).

## 4. Documentation corrections

- `README.md`
  - Fixed corrupted markdown links (`[https://...](...)` → plain URLs) and the
    `$schema` value.
  - Added explicit `"serve"` arg to all MCP client configs (Antigravity, Codex,
    Cursor, OpenCode, VS Code/Copilot; Claude Code command already had it).
  - Added security/resource-limit notes (`.env` key-only, path sandboxing and
    symlink skipping, 1 MB file cap, 1 MiB hook stdin cap, sanitized outputs,
    `.seam/` permissions).
  - Reworked Available Tools section: documented the four actual MCP tools
    (`verify_seams`, `trace_seam`, `find_dead_contracts`, `seam_map`; internal
    `nodes` is not exposed as a tool), accurate CLI subcommands/flags, path
    filter rules, and the supported extractors/wire-name comparison behavior.
- `docs/ARCHITECTURE.md`
  - Corrected tool list (four tools; `nodes` is an internal helper) and
    documented `verify_seams` indexing behavior.
  - Updated Tree-sitter languages (Rust/TS/JS/Python/Go), path sandboxing
    normalization + both-separator `..` rejection + `--paths` boundary matching,
    invalid-UTF-8 lossy decoding / hook stdin cap, and the new adversarial perf
    budget.
- `skills/seam-guard/SKILL.md`
  - Aligned tool names with actual server surface, documented `trace_seam`
    `query`/`file`, `paths`/`severity` params, hook error-only filter
    (warnings `TYPE_MISMATCH`/`ORPHAN_ENV_VAR` surfaced by `verify_seams`),
    and CLI fallback.

## 5. `/brag` launch kit (source files only — no rendering run)

Created `brag/`:

- `brag/README.md` — overview + quick capture/render pointers.
- `brag/video-script.md` — 14s voiceover + on-screen copy, scene by scene.
- `brag/storyboard.md` — 14.0s @ 30fps = 420-frame timing breakdown, colours,
  type, safe area, render paths.
- `brag/capture-terminal.md` — exact commands to capture real demo output
  (`scripts/demo.sh` on `examples/broken-fullstack`) as text or terminal video.
- `brag/capture-demo.sh` — helper that runs the demo and writes
  `brag/captures/demo.txt`; refuses to run if no binary is resolvable.
- `brag/remotion/` — self-contained Remotion composition (`package.json`,
  `tsconfig.json`, `remotion.config.ts`, `src/index.ts`, `src/Root.tsx`,
  `src/SeamLaunch.tsx`, `README.md`) with `SeamLaunch` at 1920×1080, 30fps,
  420 frames; frame-driven terminal, hook warning→silence beat, tool chips, CTA.
- `brag/ffmpeg/compose.sh` — FFmpeg filter-graph composition script (background,
  optional captured terminal overlay, timed text overlays from caption files,
  error/success washes, fade out); fallback renders text cards when no capture
  exists.

Constraints respected: no headless Chromium / Remotion / FFmpeg render was
executed; only script source files were created and shell syntax-checked with
`bash -n`. `brag/capture-demo.sh` and `brag/ffmpeg/compose.sh` were marked
executable.

## 6. Follow-ups for the `src/` owner

1. Fix invalid-UTF-8 handling in `crates/seam-mcp/src/hook.rs:33-36` so
   `hook_command_invalid_utf8_stdin_exits_zero` passes (see reproduction above).
2. Run `cargo fmt --all` to resolve remaining formatting diffs in
   `crates/seam-core/src/diff.rs` from the parallel changes.
3. Re-run release perf gate with sufficient target-dir space:
   `cargo test -p seam-mcp --test perf_gate --release --locked -- --nocapture`
   to confirm the new 50 ms adversarial-noise assertion on release hardware.
