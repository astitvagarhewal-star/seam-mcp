# Core Hardening Notes

Scope: autonomous hardening pass over `crates/seam-core/src/**` and
`crates/seam-mcp/src/**`. Tests, fixtures, scripts, docs, and README were not
modified. No new dependencies were added; all scanning remains lightweight
tree-sitter/regex parsing.

## Phase 1 — Audit baseline

- Baseline `cargo test --workspace --locked`: 28 tests passing.
- Baseline `cargo clippy --workspace --all-targets --locked -- -D warnings`:
  clean.
- Audited every extractor, `ir.rs`, `diff.rs`, `db.rs`, `index.rs`, `hook.rs`,
  `main.rs`, and `verify.rs` for panics/unwraps, path handling, determinism,
  type normalization, and framework syntax gaps.
- Confirmed existing hardening invariants: `.env` values never leave the parser,
  path traversal/symlink escapes are rejected, >1 MB files are skipped before
  parsing, SQLite uses WAL + busy timeout, and the fixture yields exactly
  4 errors + 4 `ORPHAN_ENV_VAR` warnings (8 mismatches).

## Phase 2 — Extractor / IR improvements

### `crates/seam-core/src/ir.rs`
- `normalize_route_path`: strips query strings/fragments (`?`, `#`), normalizes
  `[...]` catch-all/dynamic segments and `*` prefixed wildcards.
- Added identifier-word splitting, `apply_rename_all` (Serde/Pydantic case
  styles), and `to_snake_case`.
- `CanonicalType`:
  - Rust unwraps `Option`/`Box`/`Arc`/`Rc` (including qualified paths), handles
    `VecDeque`/`LinkedList`, `char`/`Uuid` as string.
  - TypeScript handles `Readonly<T>`, `Array`/`ReadonlyArray`, tuples, string and
    numeric literal unions, `Date`, `Readonly` wrappers.
  - Python unwraps nested `Optional`/`Union`/`Annotated`, `typing.*` prefixes,
    adds `datetime`/`date`/`UUID`/`AnyUrl` as string.
  - Go fixes `any` (no longer misclassified as a number), maps `[]byte` and
    `json.RawMessage` to JSON strings, recognizes `struct{}` objects.
  - SQL/Prisma adds numeric aliases (`int2/4/8`, `float4/8`), date/time/string
    aliases, `bytea`/`bytes`, and preserves `[]` array handling.

### `rust.rs`
- Honors container `#[serde(rename_all = "...")]`, struct-level
  `#[serde(rename = "...")]`, and `#[serde(skip)]` fields.
- Collects chained Axum method routers (`get(a).post(b)`) and Actix-style
  `web::resource("/x").route(web::get().to(h))`.
- Tightened `std::env::var` / `var_os` path matching to require an `env` parent
  segment instead of substring matching.

### `ts.rs`
- Collects interface/type-alias properties through transparent wrappers
  (`Readonly<{...}>`, intersections/unions, type arguments) without descending
  into a property's nested type.
- Adds Next.js App Router route handlers (`app/**/route.ts` exported
  `GET/POST/...`) as `Route` producers, filtering route groups `(group)` and
  parallel slots `@slot`.
- Template/query-string routes are normalized through the shared IR helper.

### `python.rs`
- Recognizes Pydantic `BaseModel`, `SQLModel`, and `TypedDict` classes.
- Honors `Field(alias=...)` / `serialization_alias=...` and class-level
  `alias_generator=to_camel|to_pascal|to_snake|to_kebab|to_lower|to_upper`.
- Splits annotation from default value at top-level `=` only, so `Field(...)`
  arguments are not mistaken for part of the type.
- Flask `methods=[...]` (or tuple) emits one route per listed method.

### `go.rs`
- Struct regex now allows camelCase/tag parsing and captures field types for
  type comparison; handles `json:""` (fallback to Go field name),
  `omitempty`, and skips `json:"-"`.
- Supports Go 1.22 `"GET /api/..."` method-prefixed patterns and
  `os.LookupEnv`.
- Fixed behavior for unnamed/embedded-style tag edge cases while keeping
  struct-field line attribution.

### `sql.rs`
- Supports schema-qualified table names in DDL and query table extraction.
- Handles `ALTER TABLE ... ADD [COLUMN] [IF NOT EXISTS]`,
  `DROP [COLUMN] [IF EXISTS]`, and emits dropped+present columns for
  `RENAME COLUMN old TO new`.
- Filters constraints (`ADD CONSTRAINT`, `DROP CONSTRAINT`, etc.) so they are
  never emitted as columns.
- Resolves simple `FROM table alias` references (`u.id` → `users.id`) with a
  stopword list to avoid treating SQL keywords as aliases.

### `prisma.rs`
- Fixed field regex to accept camelCase Prisma field names (previously fields
  like `profileId` were silently missed).
- Honors `@map`/`@@map` (already present) and now skips relation fields that
  reference another model or carry `@relation`, since they are not columns.

### `env.rs`
- `.env`: handles `export` followed by any whitespace and quoted keys.
- YAML compose: supports inline `environment: [KEY=value, ...]` and
  `environment: {KEY: value, ...}` forms; comments/blank lines no longer
  prematurely terminate an `environment:` block.

## Phase 3 — Diff, persistence, and MCP/hook hardening

- `diff.rs`
  - `verify` now uses a complete deterministic ordering key (severity, kind,
    primary file/line, message, producer/consumer refs), removing non-determinism
    for mismatches sharing kind/file.
  - `path_filter` matches path prefixes on segment boundaries (`src/api` no
    longer matches `src/apix`).
  - `check_columns` precomputes effective columns (present − dropped) per table
    instead of rebuilding them for every SQL reference.
  - `trace`, `dead_contracts`, and `seam_map` sort their outputs/examples
    deterministically; `SeamMap::totals` uses `BTreeMap` for stable JSON keys.
- `index.rs`
  - Fixed non-existent-path lexical normalization in `resolve_in_root`: it now
    normalizes the full absolute candidate instead of appending it onto `root`
    again; escape checks remain contiguous with canonicalization.
- `extract/util.rs`
  - `line_of` clamps offsets to the nearest UTF-8 char boundary (no slice panic
    on malformed offsets).
- `db.rs`
  - `all_nodes` skips rows with unknown/corrupt `NodeKind` values instead of
    defaulting them to `NodeKind::Route`.
- `hook.rs`
  - Caps stdin payload reads at 1 MB so a malformed stream cannot trigger
    unbounded allocation in the per-edit hook.
- `main.rs` / `verify.rs`
  - Rejects `..` path filter segments using both `/` and `\` separators.

## Phase 4 — Final verification

Run from repo root after all edits:

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test --workspace --locked` | 28 passed, 0 failed |
| `cargo build --release --workspace --locked` | success |
| `cargo test -p seam-mcp --test perf_gate --release --locked -- --nocapture` | passed |
| `./target/release/seam-mcp verify --root examples/broken-fullstack` | 8 mismatches: 4 errors + 4 warnings |

Release perf gate measurements:

- cold full index (info only): ~279 ms
- warm `verify`: ~7.3 ms (budget < 30 ms)
- cold process start: ~6.0 ms (budget < 15 ms)
- `hook-post-edit` incl. process start: ~4.6 ms (budget < 15 ms)
- peak RSS: ~8.9 MB (budget < 25 MB)
- release binary: 13.0 MB (budget < 20 MB)

Fixture oracle preserved: `FIELD_REMOVED`, `MISSING_ENDPOINT`, `MISSING_ENV_KEY`,
`SCHEMA_COLUMN_DRIFT` (errors) plus 4 `ORPHAN_ENV_VAR` warnings, with the original
file/line pointers.

Also exercised the new extractor paths with an ad-hoc temp workspace (Rust
`rename_all`/`skip`, TS `Readonly`/query strings/Next route handler, Python
`Field` aliases/`TypedDict`, Go 1.22 routes/`json:"-"`, SQL rename/constraint/
alias, Prisma camelCase + relation skip, inline compose env) and confirmed the
expected nodes/mismatches.

## Known limitations / follow-ups

- JSON field matching remains exact-case: camelCase vs snake_case is a real wire
  contract drift (the fixture depends on reporting it), so no case folding is
  applied to JSON fields. SQL/Prisma column names are lowercased as before; no
  hidden snake/camel equivalence is assumed for DB columns either.
- SQL remains a lightweight regex parser: alias resolution is single-level and
  does not model CTEs/subquery scoping.
- Next.js support covers App Router `route.ts/js` handlers only (not `pages/api`
  or middleware).
- Python route prefixes from `APIRouter(prefix=...)` are not resolved yet.
- Go route detection intentionally stays uppercase (`r.GET`, `http.HandleFunc`)
  to avoid misclassifying ordinary method calls like `client.Get` as routes.
- Type mismatches continue to ignore optionality/nullability by design
  (`Option<T>`, `T | null`, `*T` normalize to the underlying scalar).
