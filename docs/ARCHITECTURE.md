# Architecture

seam-mcp detects cross-boundary wire-contract drift (API ↔ frontend, schema ↔ SQL,
env ↔ code) across full-stack repos in milliseconds, right inside the coding
agent's loop. This document is the architectural reference: how the workspace is
laid out, how data flows end to end, and the invariants the design must never
violate.

## Workspace layout

```
seam-mcp/
├── Cargo.toml                  # workspace: members = crates/seam-core, crates/seam-mcp
├── .mcp.json                   # MCP server config: runs the `seam-mcp` binary directly ("serve")
├── .claude-plugin/             # plugin manifests (plugin.json, marketplace.json)
├── hooks/
│   └── hooks.json              # PostToolUse on Write|Edit|MultiEdit → `seam-mcp hook-post-edit`
├── skills/
│   └── seam-guard/SKILL.md     # agent skill that teaches the model when/how to run verify
├── scripts/
│   ├── run-seam.sh             # launcher: prefers `seam-mcp` on PATH → target/release → target/debug
│   ├── demo.sh                 # end-to-end demo on the seeded fixture
│   └── package-release.sh      # tars dist/seam-mcp-<os>-<arch>.tar.gz for GitHub releases
├── .github/workflows/
│   ├── ci.yml                  # fmt / clippy / test (ubuntu+macos) / demo-smoke
│   └── release.yml             # cross-compile + publish GitHub release on tags
├── docs/
│   └── ARCHITECTURE.md         # this file
├── examples/
│   └── broken-fullstack/       # fixture with 4 seeded cross-boundary bugs (demo + perf gate)
└── crates/
    ├── seam-core/              # library: the whole engine, no I/O policy of its own
    │   └── src/
    │       ├── lib.rs          # pub mods + re-exports Result/SeamError
    │       ├── error.rs        # SeamError (thiserror) — the only error type; no unwrap/expect/panic
    │       ├── ir.rs           # ContractNode, NodeKind, Mismatch/MismatchKind, CanonicalType, sanitize_text
    │       ├── index.rs        # Lang, gitignore-aware walker, canonical_root / resolve_in_root sandboxing
    │       ├── db.rs           # Store: SQLite (WAL, synchronous=NORMAL, busy_timeout=5000) at <root>/.seam/seam.db
    │       ├── diff.rs         # deterministic seam diff engine (producers ↔ consumers)
    │       ├── lazy_re.rs      # panic-free lazy regex (invalid pattern → warn + never match)
    │       └── extract/        # one ContractExtractor per language + mod.rs registry + util.rs helpers
    │           ├── mod.rs  util.rs  env.rs  sql.rs  prisma.rs
    │           ├── rust.rs  ts.rs  go.rs  python.rs
    └── seam-mcp/               # binary crate: stdio MCP server, hook, CLI — the only place I/O policy lives
        └── src/
            ├── main.rs         # clap CLI (serve | hook-post-edit | verify) + rmcp #[tool_router]:
            │                   #   verify_seams, trace_seam, find_dead_contracts, seam_map
            │                   #   (internal `nodes` helper indexes and loads the contract graph)
            ├── hook.rs         # one-shot PostToolUse hook process
            ├── verify.rs       # `seam-mcp verify` one-shot CLI (--root/--paths/--severity/--json)
            └── lib.rs
```

Boundary rule: **all extraction/indexing/diffing logic lives in `seam-core`;
`seam-mcp` only wires it to stdio JSON-RPC, the hook protocol, and the CLI.**
That keeps the engine testable without spawning processes.

## End-to-end data flow

1. **Incremental indexing → SQLite graph cache.** `Store::open` canonicalizes the
   workspace root and opens `<root>/.seam/seam.db` (dir `0700`, db file `0600`,
   WAL + `synchronous=NORMAL` + `busy_timeout=5000` set before anything else so
   concurrent MCP calls never see `SQLITE_BUSY`). `index_repo` walks the repo
   with the `ignore` crate (gitignore-aware, `follow_links(false)`, skip dirs
   like `node_modules`/`target`/`.git`), and `index_file` stores per file:
   path, blake3 hash, language, mtime, size. The (mtime, size) fast path skips
   re-hashing unchanged files; files over 1 MB are skipped; each path is
   canonicalized *before* reading, and anything resolving outside the root
   (symlink escape) is skipped cleanly.
2. **Extraction → normalized Contract IR.** `extract::extract_file(rel, text)`
   dispatches on `Lang` to a `ContractExtractor` (tree-sitter for Rust/TS/JS/
   Python/Go, regex-based `LazyRe` for SQL/Prisma/.env/YAML, etc.). Every extractor emits
   `ContractNode`s — `Route`, `JsonField`, `Column`, `EnvKey` producers and
   `FetchCall`, `SqlRef`, `EnvRead` consumers — with `file:line`. `.env` files
   are parsed **key-only**: only the key names ever enter the IR. All node
   fields pass through `sanitize_text` (control chars stripped, byte-bounded).
   Types are normalized into `CanonicalType` (`Null/Boolean/Number/String/
   Array/Object/Unknown`) via per-language `from_rust` / `from_ts` / `from_python`
   / `from_go` / `from_sql`, so `Option<T>`, `T | null`, `T | undefined`, SQL
   `NULL`, and Go `*T` all compare equal.
3. **Diff → mismatches.** `diff.rs` matches producers to consumers across
   languages (route paths normalized: `{id}` ↔ `${id}` ↔ `:id`) and emits
   deterministic, sorted `Mismatch`es: `MISSING_ENDPOINT`, `FIELD_REMOVED`,
   `TYPE_MISMATCH`, `SCHEMA_COLUMN_DRIFT`, `MISSING_ENV_KEY`, `ORPHAN_ENV_VAR`,
   each with exact `file:line` on both sides. Comparison is on `CanonicalType`,
   never on raw source strings.
4. **Serving.** Three front doors, all reading the same store:
   - `seam-mcp serve` — long-lived rmcp stdio MCP server exposing the tools
     `verify_seams`, `trace_seam`, `find_dead_contracts`, `seam_map`
     (`verify_seams` opens the store, runs `index_repo`, and diffs; the other
     tools load the indexed graph via the internal `nodes` helper). All
     `Store`/diff work runs inside `spawn_blocking` behind a semaphore sized by
     `available_parallelism()`; `SeamError` maps to MCP errors with a
     `{"seam_error": kind}` payload, and `PathEscape` returns a generic message
     (details go to stderr). Path filters reject `..` segments using `/` or `\`.
   - `seam-mcp hook-post-edit` — one-shot PostToolUse hook (wired in
     `hooks/hooks.json`): reads a stdin JSON payload capped at 1 MiB,
     re-indexes only the edited files from the payload, sandboxing every
     `file_path` to the workspace root (rejected paths are skipped, never
     read); prints a <10-line warning only when an error touches an edited
     file, otherwise empty stdout; diagnostics go to stderr. Synchronous by
     design — it fires once per tool call.
   - `seam-mcp verify` — one-shot CLI (`--root/--paths/--severity/--json`) for
     CI and scripts; rejects `..` segments in `--paths` using either separator,
     and `--paths` prefix filtering matches on path boundaries
     (`src/api` does not match `src/apix`).

## Invariants

These are load-bearing. Breaking any of them breaks the product's promise:

- **stderr-only logging on stdio paths.** `serve` and `hook-post-edit` speak
  JSON-RPC / hook JSON on stdout, so *all* tracing goes to stderr
  (`tracing_subscriber` with `with_writer(std::io::stderr)`). Nothing may ever
  `println!` diagnostic output on the stdio channel.
- **Key-only `.env` — zero secret persistence.** Env extractors record key
  names only; values are never stored in SQLite, never returned by tools, never
  printed by the hook. Pinned by `crates/seam-mcp/tests/hardening.rs`, which
  scans node fields, raw db bytes (incl. `-wal`), and hook output for a seeded
  secret value.
- **Workspace-root sandboxing.** Every path from any input (CLI args, MCP
  params, hook payload `file_path`s) goes through `resolve_in_root` /
  `canonical_root`: canonicalize (falling back to lexical normalization of the
  full candidate path), then verify the result stays under the canonical root,
  else `SeamError::PathEscape`. `..` filter segments are rejected outright
  (both `/` and `\` separators). Symlinks (files or directories) that resolve
  outside the root are skipped, never read.
- **No panics in non-test code.** `SeamError` (thiserror) is the only error
  type in `seam-core`; no `unwrap`/`expect`/`panic!`. Regexes compile through
  `LazyRe`, where an invalid pattern logs a warning and never matches instead
  of panicking.
- **Input hygiene.** Files over 1 MB are skipped; invalid UTF-8 is decoded
  lossily rather than crashing; all extracted text passes `sanitize_text`
  (strips control characters except `\n`/`\t`, enforces a byte cap, clamps to
  UTF-8 char boundaries); MCP payloads are recursively length-bounded by
  `sanitize_payload`; hook stdin is capped at 1 MiB.
- **Performance budgets, gated in CI.** `crates/seam-mcp/tests/perf_gate.rs`
  asserts (release builds only; debug runs just print): warm `verify` < 30 ms,
  cold process start < 15 ms, `hook-post-edit` incl. process start < 15 ms,
  peak RSS < 25 MB, stripped release binary < 20 MB, and warm `verify` over the
  fixture plus adversarial malformed-UTF-8/binary/deeply-nested files < 50 ms.
  The CI `test` job runs it with
  `cargo test -p seam-mcp --test perf_gate --release --locked`.
- **Concurrency safety.** SQLite is opened with `busy_timeout=5000` *before*
  switching to WAL (with a race-tolerant retry), and all blocking store work in
  the MCP server is serialized through a semaphore + `spawn_blocking`, so
  parallel tool calls can't corrupt the index or deadlock the runtime.

## Cross-Language Normalization

### Name Canonicalization

The `canonical_name()` function normalizes identifiers across languages:
- Handles snake_case (`user_id`), camelCase (`userId`), PascalCase (`UserID`),
  and kebab-case (`user-id`) → `user_id`
- Used for struct/type matching where naming conventions differ across languages

### Nullability Detection

The IR includes `Nullability` (Required/Optional) and `NullabilitySeverity` (Breaking/Warning):
- Backend `Option<T>` / `T | null` / `*T` / `NULL` → `Nullability::Optional`
- Backend `T` / `T | undefined?` / non-nullable pointer / `NOT NULL` → `Nullability::Required`
- Severity tiers:
  - **Breaking (Error):** Backend required + frontend optional → potential runtime null errors
  - **Warning:** Backend optional + frontend required → defensive coding (handles missing values)

### Incremental Index GC

The SQLite index supports incremental garbage collection:
- `current_files()` returns the set of files currently indexed
- `purge_stale_entries(&current_files)` removes nodes for files that no longer exist
- `index_repo_and_purge()` combines both operations for clean post-edit indexing
