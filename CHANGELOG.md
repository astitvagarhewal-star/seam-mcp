# Changelog

All notable changes to seam-mcp are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); this project adheres to
[Semantic Versioning](https://semver.org/).

## [0.1.0] — 2026-12-15

First public release. seam-mcp is a Claude Code plugin (MCP stdio server + PostToolUse hook +
seam-guard skill) that detects cross-boundary wire-contract drift in full-stack repos in under
30ms, inside the coding agent's loop.

### Added

- **MCP server** (`seam-mcp serve`, rmcp over stdio) with 4 tools:
  - `verify_seams(paths?, severity?)` — scan repo (or scoped paths), return structured mismatches
    (`MISSING_ENDPOINT`, `FIELD_REMOVED`, `TYPE_MISMATCH`, `SCHEMA_COLUMN_DRIFT`,
    `MISSING_ENV_KEY`, `ORPHAN_ENV_VAR`) with exact `file:line` on both sides and severity levels.
  - `trace_seam(query, file?)` — full blast radius of an endpoint / JSON field / SQL column / env var.
  - `find_dead_contracts(scope?)` — orphan routes, dead fetch calls, unread env keys.
  - `seam_map()` — compact token-efficient map of all cross-language boundaries.
- **PostToolUse hook** (`seam-mcp hook-post-edit`): re-indexes only the edited file (blake3
  hash-skip), warns in <10 lines only when a seam connected to that file breaks; silent (exit 0,
  zero output) when clean.
- **CLI** (`seam-mcp verify --root --paths --severity --json`) for CI gating.
- **Extractors** (tree-sitter + regex): Rust (Axum route macros + `.route(...)`, Serde structs
  incl. `#[serde(rename)]`, `sqlx::query!`/`query_as!`/`query_scalar!` raw strings,
  `std::env::var`), TypeScript/TSX (fetch, axios incl. `axios.create` aliases, React Query
  `useQuery`/`useMutation`, Express incl. `express.Router()`, Drizzle `pgTable`/`mysqlTable`/
  `sqliteTable` column producers, interfaces & type aliases, `process.env`), Python
  (FastAPI/Flask decorators incl. `<id>` params and `methods=[...]`, Pydantic models, SQL string
  literals, `os.environ`/`os.getenv`/`getenv`), Go (`net/http` `HandleFunc`/`Handle` + method
  handlers, struct `json:"..."` tags, `os.Getenv`, SQL strings), Prisma schema (`model` + `@@map`/
  `@map`), SQL DDL (`CREATE TABLE` / `ALTER TABLE ADD|DROP COLUMN`), `.env*` and
  `docker-compose.yml` `environment:` keys.
- **Route normalization** across `{id}` / `${id}` / `:id` / `<id>` / `*` dynamic segments.
- **Cross-language type mapping** (`json_type` per language) so `String` ↔ `string` ↔ `str`
  match but `u64` ↔ `string` is a `TYPE_MISMATCH`.
- **Incremental SQLite index** at `<root>/.seam/seam.db`, `ignore`-crate repo walk respecting
  `.gitignore`, blake3 hash-skip per file.
- **Perf**: release profile LTO thin + strip + codegen-units=1; automated perf gate
  (`crates/seam-mcp/tests/perf_gate.rs`, release-only): warm verify ~5ms, cold start ~5ms,
  hook ~5ms, peak RSS ~9MB, binary ~12MB (gates: 30ms / 15ms / 15ms / 25MB / 20MB).
- **Plugin packaging**: `.claude-plugin/marketplace.json` + `plugin.json`, `.mcp.json`,
  `hooks/hooks.json`, `skills/seam-guard/SKILL.md`, `scripts/run-seam.sh` launcher
  (prebuilt binary → debug binary → cargo build --release).
- **Demo & fixture**: `examples/broken-fullstack/` (Axum + React/TS + SQL migrations + `.env` +
  docker-compose, 4 seeded error-level bugs) and `scripts/demo.sh` showing verify output, a
  breaking-edit hook warning, and a silent clean-repo hook.
- **Tests**: 11 extractor/diff unit tests + 5 end-to-end integration tests (seeded bugs caught
  with exact `file:line`, hook lifecycle, stdio tools smoke) + release perf gate.
- **Release packaging**: `scripts/package-release.sh` builds and tars the prebuilt binary into
  `dist/seam-mcp-<os>-<arch>.tar.gz` for attaching to GitHub releases.

[0.1.0]: https://github.com/astitvagarhewal-star/seam-mcp/releases/tag/v0.1.0
