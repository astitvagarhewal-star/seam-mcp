# AGENTS.md — seam-mcp

Single-binary Rust MCP server (`crates/seam-mcp`) + analysis engine (`crates/seam-core`) that detects cross-boundary wire-contract drift. Rust 1.85+ required (bundled SQLite + Tree-sitter grammars need a C compiler).

## Layout

- `crates/seam-core` — lib `seam-mcp-core`: Tree-sitter/regex extractors (`src/extract/`: rust, ts, javascript, python, go, sql, prisma, env), SQLite contract graph (`db.rs`), diff engine (`diff.rs`).
- `crates/seam-mcp` — bin `seam-mcp`: MCP stdio server + CLI. Stdout is the JSON-RPC channel: **all logging must go to stderr** (tracing-subscriber is preconfigured for this in `main.rs` and `hook.rs`).
- `examples/broken-fullstack/` — seeded fixture: `verify` must report exactly 4 errors (FIELD_REMOVED, MISSING_ENDPOINT, MISSING_ENV_KEY, SCHEMA_COLUMN_DRIFT) + 4 ORPHAN_ENV_VAR warnings. Integration tests copy it to a temp dir.
- `scripts/demo.sh` — end-to-end demo; **requires a prebuilt binary** (CI builds `--release` before running it). `scripts/run-seam.sh` resolves the binary PATH → `target/release` → `target/debug` and never auto-builds.
- `.seam/` — SQLite index cache, gitignored. `*.db` also gitignored.

## Verify / test commands

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo test -p seam-mcp --test perf_gate --release --locked -- --nocapture  # perf gate; thresholds asserted only in release
cargo test -p seam-mcp --test integration        # single suite (fixture-based)
cargo test -p seam-core --test extractors        # extractor unit tests
```

CI (`.github/workflows/ci.yml`) runs fmt, clippy, tests on ubuntu+macos, the release perf gate, then `demo-smoke`. Match that order locally before pushing.

## CLI surface (clap subcommands in `main.rs`)

- `seam-mcp serve` — MCP server over stdio; root = cwd canonicalized.
- `seam-mcp verify --root <path> [--paths a,b] [--severity error|warning] [--json]` — one-shot CI check; exit 0 even with mismatches (mismatches are printed, not fatal).
- `seam-mcp hook-post-edit` — one-shot Claude Code PostToolUse hook. Reads JSON from stdin (`cwd`, `tool_input.file_path` or `tool_input.edits[].file_path`); **empty stdout = clean, always exit 0** (errors → stderr only). Warns only on `Severity::Error` mismatches touching the edited file, capped at 10 lines.

## Conventions that bite

- **Version skew is real**: `seam-mcp` crate is `0.1.1`, `seam-mcp-core` is `0.1.0` (workspace version). Don't "fix" one to match the other without a version-bump commit.
- **Hook/MCP path sandboxing**: any path with `..` or resolving outside the workspace root is rejected (`SeamError::PathEscape`); never echo rejected paths back over MCP.
- **Env-var privacy**: `.env` files are parsed for **key names only** — values must never be persisted to SQLite or returned in tool/hook output (hardening tests enforce this).
- **Hook filters**: warnings (ORPHAN_ENV_VAR etc.) belong to `verify_seams`/`find_dead_contracts`, never the edit hook.
- Extractor work is blocking: in `serve`, route it through `run_blocking` (semaphore-bounded `spawn_blocking`); the hook subcommand stays synchronous by design.
- `TESTING_REPORT.md` records hands-on detection results; re-run `verify` against `examples/broken-fullstack` after changing extractors/diff logic to confirm the seeded bugs still fire.

## Obsidian Progress Logging
- After completing any meaningful task, milestone, bug fix, or session in this repo, append a concise timestamped entry to `/home/Astitva/Documents/Obsidian Vault/Seam-MCP/worklog.md`.
- Entry format: `## YYYY-MM-DD HH:MM - [Claude Code] <Short Summary>` followed by bullet points of files changed, decisions made, and next steps.
