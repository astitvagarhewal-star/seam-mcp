# PLAN.md — 30-day iterative roadmap for seam-mcp

One commit per day (minimum). Phase 1 (Days 1–10) ships a working end-to-end v1.

## Status — 2026-12-15: ALL PHASES COMPLETE ✅ — v0.1.0 shipped AND LIVE on GitHub (commit `f375cf9` on `main`, tag `v0.1.0`, release with binary asset — see CHANGELOG.md)

Days 1–10 are implemented and green: `cargo test --workspace` 11/11 passing; the 4 seeded
bugs in `examples/broken-fullstack/` are caught with exact `file:line` on both sides
(`FIELD_REMOVED`, `MISSING_ENDPOINT`, `MISSING_ENV_KEY`, `SCHEMA_COLUMN_DRIFT` + `ORPHAN_ENV_VAR`
warnings); `hook-post-edit` prints a <10-line warning on a breaking edit and empty stdout when
clean; MCP stdio `tools/list` + `tools/call` smoke-tested for all 4 tools.

Day 14 perf gate is automated in `crates/seam-mcp/tests/perf_gate.rs` (single sequential test,
min-of-N timings; thresholds enforced only under `cargo test --release` so debug runs just print).
Measured on the release binary 2026-12-14: warm `verify` 5.4ms (gate <30ms), cold process start
5.3ms (gate <15ms), `hook-post-edit` 4.0ms incl. process start (gate <15ms), peak RSS 8.5MB
(gate <25MB), binary 11.7MB stripped (gate <20MB); full cold index 149ms (info only).
Days 18–20 (severity filter, `--paths` scoping, `--json` for CI, MCP `paths`/`severity` params)
are implemented in `diff.rs` / `main.rs` / `verify.rs`.

2026-12-15 final push — everything below is DONE and verified: `cargo test --workspace` 16/16
passing (11 extractor/diff + 5 integration), release perf gate green (warm verify 5.2ms,
cold start 5.2ms, hook 4.8ms, RSS 9.1MB, binary 12.4MB), `scripts/demo.sh` runs end-to-end
(verify catches the seeded bugs, hook warns on a breaking edit, silent on a clean repo).

2026-12-15 shipped to GitHub (user approved the push): `main` pushed at `f375cf9`, tag `v0.1.0`
pushed, release https://github.com/astitvagarhewal-star/seam-mcp/releases/tag/v0.1.0 published
with asset `seam-mcp-linux-x86_64.tar.gz`. Install: `/plugin marketplace add astitvagarhewal-star/seam-mcp`.
**Nothing left in this plan — all 30 days complete.**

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

- **Days 11–13** ✅ DONE 2026-12-14 — Integration tests in `crates/seam-mcp/tests/integration.rs` + `crates/seam-core/tests/extractors.rs`: every seeded bug caught with exact `file:line`; empty-stdout-after-fix hook lifecycle; stdio `tools/list`/`tools/call` smoke test; path-parameter normalization (`{id}` ↔ `${id}` ↔ `:id`).
- **Day 14** ✅ DONE 2026-12-14 — Perf gate automated in `crates/seam-mcp/tests/perf_gate.rs` (release-only thresholds: warm `verify` < 30ms, cold start < 15ms, hook < 15ms, RSS < 25MB, binary < 20MB); release profile tuned (LTO thin, strip, codegen-units=1).
- **Days 15–17** ✅ DONE 2026-12-15 — More consumers/producers: React Query (`useQuery`/`useInfiniteQuery`/`useMutation` string paths), axios incl. `axios.create(...)` aliases, Express (`app.<verb>` incl. `express.Router()` aliases), `sqlx::query!`/`query_as!`/`query_scalar!` raw strings (incl. `r##"..."##`), Prisma `model` blocks (`@@map`/`@map` → Column producers), Drizzle `pgTable`/`mysqlTable`/`sqliteTable` column producers. Covered by tests in `crates/seam-core/tests/extractors.rs`.
- **Days 18–20** ✅ implemented 2026-12-14 — Severity filtering (`verify_seams severity=error|warning`, `--severity`), `--paths` scoping + MCP `paths`, `--json` output mode for CI.

## Phase 3 — ecosystem (Days 21–30)

- **Days 21–24** ✅ DONE 2026-12-15 — Additional backend extractors: Python (FastAPI/Flask decorators incl. `<int:id>` params and `methods=["POST"]`, Pydantic `BaseModel` fields, `os.environ`/`os.getenv`/`getenv`, SQL string literals), Go (`net/http` `HandleFunc`/`Handle` + `mux.HandleFunc`, struct `json:"name"` tags → JsonField, `os.Getenv`, SQL strings); cross-language field drift tested Python↔TS in `extractors.rs` (`cross_language_field_drift_python_vs_ts`).
- **Days 25–27** ✅ DONE 2026-12-15 — Marketplace polish: `marketplace.json` owner set to `astitvagarhewal-star`, README install docs with 3 options (plugin via `/plugin marketplace add astitvagarhewal-star/seam-mcp`, prebuilt release binary from GitHub releases, `cargo install --path`), `scripts/package-release.sh` builds + tars `dist/seam-mcp-<os>-<arch>.tar.gz` for release attachment; release binary verified at 12.4MB stripped.
- **Days 28–29** ✅ DONE 2026-12-15 — README: mermaid architecture diagram, "How it works" deep dive (IR, extractors, route normalization, incremental indexing, diff engine), real demo output; `scripts/demo.sh` runs verify on `examples/broken-fullstack`, a breaking-edit hook warning, and a silent clean-repo hook.
- **Day 30** ✅ DONE 2026-12-15 — v0.1.0 release: `CHANGELOG.md` entry, PLAN.md finalized, release build + full test suite green (16/16 + perf gate), commit `f375cf9` + tag `v0.1.0` on `main`, pushed to GitHub and release published at `astitvagarhewal-star/seam-mcp/releases/tag/v0.1.0` with the prebuilt binary `seam-mcp-linux-x86_64.tar.gz` attached.
