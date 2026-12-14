# PLAN.md — 30-day iterative roadmap for seam-mcp

One commit per day (minimum). Phase 1 (Days 1–10) ships a working end-to-end v1.

## Status — 2026-12-14: Phase 1 COMPLETE ✅ (verified)

Days 1–10 are implemented and green: `cargo test --workspace` 10/10 passing; the 4 seeded
bugs in `examples/broken-fullstack/` are caught with exact `file:line` on both sides
(`FIELD_REMOVED`, `MISSING_ENDPOINT`, `MISSING_ENV_KEY`, `SCHEMA_COLUMN_DRIFT` + `ORPHAN_ENV_VAR`
warnings); `hook-post-edit` prints a <10-line warning on a breaking edit and empty stdout when
clean; MCP stdio `tools/list` + `tools/call` smoke-tested for all 4 tools. Measured on the release
binary: warm `verify` 8ms, hook 6ms (incl. process start), peak RSS 15MB, binary 11.7MB stripped.
Remaining work is Phase 2 (harden) and Phase 3 (ecosystem) below.

## Phase 1 — working end-to-end (Days 1–10) ✅ DONE 2026-12-14

- **Day 1** — Repo scaffold: `git init`, Cargo workspace (`seam-core` + `seam-mcp`), dependency compile spike proving rmcp 3.13 + tree-sitter 0.27 grammar set + rusqlite (bundled) + blake3 + ignore compile together. Plugin manifests (`.claude-plugin/`, `.mcp.json`, `hooks/hooks.json`, `skills/seam-guard/SKILL.md`, `scripts/run-seam.sh`).
- **Day 2** — rmcp stdio spike: `serve` subcommand answering `tools/list` / `tools/call` over piped JSON-RPC; README quickstart; `PLAN.md`.
- **Day 3** — seam-core IR: `ContractNode` / `SeamEdge` types, mismatch kinds, SQLite schema (`files`, `nodes`, `edges`).
- **Day 4** — Incremental indexer: blake3 hash-skip, `ignore`-based repo walk, delete-then-reinsert nodes per file.
- **Day 5** — TypeScript/TSX extractor: `fetch`/axios call sites (method + path) and TS interfaces (name + fields + types).
- **Day 6** — Rust extractor: Axum route macros (`#[get("/api/...")]` → method + path) and Serde structs (field names incl. `#[serde(rename)]`, basic types).
- **Day 7** — SQL extractor: `CREATE TABLE` / `ALTER TABLE ... ADD|DROP COLUMN` producers; raw SQL string literals in code as consumers (table.column refs).
- **Day 8** — Env/config extractor: `.env` / `.env.example` keys and `docker-compose.yml` `environment:` keys as producers; `std::env::var("X")` / `process.env.X` reads as consumers.
- **Day 9** — Seam diff engine: match producers↔consumers, emit `MISSING_ENDPOINT`, `FIELD_REMOVED`, `TYPE_MISMATCH`, `SCHEMA_COLUMN_DRIFT`, `MISSING_ENV_KEY`, `ORPHAN_ENV_VAR` with `file:line` on both sides.
- **Day 10** — The 4 MCP tools (`verify_seams`, `trace_seam`, `find_dead_contracts`, `seam_map`) + `hook-post-edit` subcommand (empty stdout when clean, <10-line warning when broken) + `examples/broken-fullstack/` fixture with 4 seeded bugs + integration tests; `cargo test` green.

## Phase 2 — harden (Days 11–20)

- **Days 11–13** — Integration tests: every seeded bug caught with exact `file:line`; empty-stdout-after-fix; stdio `tools/list`/`tools/call` smoke test; path-parameter normalization (`{id}` ↔ `${id}`).
- **Day 14** — Perf gate: `verify_seams` < 30ms on fixture, cold start < 15ms, RSS < 25MB; release profile tuned (LTO, strip).
- **Days 15–17** — More consumers/producers: React Query / axios wrappers, `sqlx::query!` raw strings, Prisma/Drizzle schema files as column producers.
- **Days 18–20** — Severity filtering (`verify_seams severity=error|warning`), `--paths` scoping, JSON output mode for CI.

## Phase 3 — ecosystem (Days 21–30)

- **Days 21–24** — Additional backend extractors: Python FastAPI/Flask + Pydantic, Express, Go (net/http) — grammar crates already vendored.
- **Days 25–27** — Marketplace polish: `marketplace.json` verified, install docs (`/plugin marketplace add <user>/seam-mcp`), prebuilt release binaries.
- **Days 28–29** — README architecture diagram, demo GIF/script, "how it works" deep dive.
- **Day 30** — v0.1.0 release: tag, changelog, announce.
