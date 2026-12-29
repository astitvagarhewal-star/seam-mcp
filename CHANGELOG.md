# Changelog

All notable changes to seam-mcp are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); this project adheres to
[Semantic Versioning](https://semver.org/).

## [0.3.0] — 2026-12-30

### Added

- **SARIF v2.1.0 export:** `seam-mcp verify --format sarif` emits GitHub Code Scanning results with primary/related locations and error/warning level mapping; SARIF is still printed when `--fail-on` trips (#19, closes #9).
- **`seam-ignore` for env/compose and Prisma:** suppress specific env/compose and Prisma findings with `seam-ignore` directives (inline or on the preceding line); string literals containing the directive are not treated as comments (#20, closes #15).
- **Kotlin extractor:** JVM data-class / DTO contracts (`.kt`) participate in cross-language drift and nullability detection (#21, closes #11).
- **Swift extractor:** Codable model contracts (`.swift`) participate in cross-language drift detection (#23, closes #12).
- **Composite GitHub Action:** `action.yml` plus a CI/SARIF example run `seam-mcp verify` in workflows and upload results to GitHub Code Scanning (#22).
- **MCP Registry publishing workflow:** `.github/workflows/publish-mcp.yml` publishes `server.json` via GitHub OIDC on release tags and manual dispatch (pinned `mcp-publisher` v1.8.42 with Sigstore verification) (#17).

## [0.2.1] — 2026-12-27

### Added

- **CI exit-code gate:** `seam-mcp verify --fail-on <none|error|warning>` (default `none`) exits `1`
  when a printed mismatch meets the threshold. Evaluation happens after `--paths` and `--severity`
  filtering; the default behavior remains exit `0`.

### Fixed

- **Release workflow permissions:** `.github/workflows/release.yml` now requests `contents: write`,
  so tag-triggered releases can create the GitHub Release and upload assets under read-only
  repository defaults.
- **Nullability documentation:** clarified that basic drift such as Go `*string` vs TypeScript
  `string` is detected by a separate heuristic layer. Unified nullable representation in
  `CanonicalType` remains tracked separately in #10.

## [0.2.0] — 2026-12-26

### Changed

- **Repo hygiene:** hardened `.gitignore` (build output, `dist/`, `.seam/`, `node_modules/`, `brag-output*/`, large `*.mp4` renders with explicit `!docs/demo.gif` allow-list, OS/editor junk, scratch logs) and removed the tracked `brag-output/` scratch directory.
- **Release packaging:** `scripts/package-release.sh` now emits release-matching `seam-mcp-<os>-<arch>.tar.gz.sha256` sidecars for `linux-x64`, `macos-arm64`, `macos-x64`, and `windows-x64`; `.github/workflows/release.yml` adds the `x86_64-apple-darwin` macOS target and uploads checksums with each archive.
- **Prebuilt installer:** added POSIX `scripts/install.sh` (OS/arch detection, optional `SEAM_VERSION`/`INSTALL_DIR`, SHA-256 verification when published, installs to `~/.local/bin` without root).
- **README conversion overhaul:** centered hero with badges and demo-GIF slot, exact verified polyglot-commerce output, copy-paste Quick Start (prebuilt, Cargo, Claude Code plugin, other agents), Star History chart, and `mcp-name` preserved for MCP Registry ownership.
- **Publishing metadata:** added repository, keywords, categories, and readme metadata to both crates' `Cargo.toml`.
- **Claude Code plugin docs:** README Option B now uses the manifest marketplace name `seam-mcp-marketplace` (`seam-mcp@seam-mcp-marketplace`).
- **Release packaging:** scripts/package-release.sh and scripts/run-seam.sh now respect `CARGO_TARGET_DIR` environment variable for reproducible builds.
- **Publishing metadata:** Bumped all version fields to `0.2.0` in Cargo.toml, server.json, and .claude-plugin manifests.
- **README install blocks:** Added prominent, copy-pasteable installation sections for Claude Code plugin, MCP server stdio, and Cargo/prebuilt binary.
- **Version bump:** Updated workspace version to `0.2.0` with matching crate dependency versions and regenerated Cargo.lock.
- **Production hardening finalization:**
  - Updated `.gitignore` to exclude `brag-output/`, `brag-output-*/`, `*.mp4`, and SQLite files
  - Cleaned duplicate build artifacts in `brag-output-2026-12-15-171721/` and `brag-output/work/node_modules/`
  - UTF-8 stdin handling: hook exits 0 with empty stdout on invalid UTF-8 (verified by `hook_command_invalid_utf8_stdin_exits_zero` test)
- **Cross-layer name normalization:** Struct names from different languages (snake_case, camelCase,
  PascalCase) now match via `canonical_name()` function, allowing `user_id` (Python/SQL),
  `userId` (TypeScript), and `UserID` (Go) to be recognized as the same entity. Schema names
  are canonicalized during matching while field names remain exact (JSON wire format must match).
- **Nullability severity tiers:** Added `Nullability` enum (Required/Optional) and `NullabilitySeverity`
  enum (Breaking/Warning) to detect when backend and frontend have different nullability expectations.
  Backend required + frontend optional → Error (Breaking); backend optional + frontend required →
  Warning. This catches cases where nullability differences could cause runtime errors.
- **Incremental index garbage collection:** Added `current_files()` and `purge_stale_entries()` methods
  to `Store` for identifying and removing nodes from deleted/renamed files. Added `index_repo_and_purge()`
  convenience method that does full indexing + cleanup in one call.
- **Production hardening pass** across the workspace:
  - `SeamError` (thiserror) in seam-core replaces `anyhow` + all `unwrap()`/`expect()`/`panic!`
    in library and server paths; MCP tools map it into structured error responses with a
    machine-readable `seam_error` kind.
  - Unified `ContractExtractor` trait for all languages; `CanonicalType` normalizes primitives,
    arrays, and maps so the diff engine compares canonical types with deterministic ordering.
    Nullability is tracked separately by a heuristic `Nullability` layer (see #10 for unifying it
    inside `CanonicalType`).
  - SQLite: WAL + `synchronous=NORMAL` + `busy_timeout=5000` on every connection (journal-mode
    switch is race-tolerant); all tree-sitter parsing and rusqlite work in the MCP server runs in
    `spawn_blocking` bounded by a semaphore sized to `available_parallelism()`; per-file
    `(mtime, size, blake3 hash)` fast path so the hook re-indexes only modified files.
  - Security: all incoming paths canonicalized and sandboxed to the workspace root; gitignore-aware
    walker that never follows symlinks; `.env` extraction keeps only the key (values never reach
    SQLite or tool output — test-pinned); files > 1MB skipped before parsing; MCP payload strings
    stripped of control chars and length-bounded.
  - Observability: `tracing-subscriber` in both crates, logging strictly to stderr (stdout stays
    pure JSON-RPC); `seam-mcp` binary invoked directly in `.mcp.json` / `hooks/hooks.json`
    (no wrapper coupling); `scripts/run-seam.sh` is now an optional convenience launcher.
- `PLAN.md` moved to `docs/ARCHITECTURE.md`; added `LICENSE` (MIT), `CONTRIBUTING.md`,
  `SECURITY.md`, CI (fmt/clippy/test on ubuntu + macos) and release workflows (linux-x64,
  macos-arm64, windows-x64 binaries on `v*` tags).

### Added

- **Shared-types regression test:** `crates/seam-core/tests/shared_types.rs` asserts `examples/monorepo-shared-types/` produces zero false-positive drift mismatches.
- **Cross-language nullability detection:** `Nullability` and `NullabilitySeverity` types with
  `from_type_annotation()` methods to parse language-specific nullability syntax and compute severity
  tiers for type mismatches.
- **Incremental GC:** `current_files()` returns indexed file set; `purge_stale_entries()` removes
  stale nodes/rows for deleted/renamed files.
- **Performance regression test:** `large_repo_perf_regression` test simulates a 200-file mixed
  polyglot repo (TS + Rust + SQL + Prisma) to ensure hook execution stays within budget (< 500ms).
- Tests: `.env` values never persisted/leaked (raw db byte scan), path-escape rejection,
  >1MB skip, concurrent hook+verify without lock errors (`crates/seam-mcp/tests/hardening.rs`);
  `CanonicalType` normalization + extractor registry coverage
  (`crates/seam-core/tests/canonical_type.rs`); cross-layer name normalization tests;
  nullability severity tier tests; incremental GC tests.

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
[0.2.0]: https://github.com/astitvagarhewal-star/seam-mcp/releases/tag/v0.2.0
[0.2.1]: https://github.com/astitvagarhewal-star/seam-mcp/releases/tag/v0.2.1
[0.3.0]: https://github.com/astitvagarhewal-star/seam-mcp/releases/tag/v0.3.0
