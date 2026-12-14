# seam-mcp

**Cross-boundary wire-contract drift detection for full-stack repos — in under 30ms, without leaving the coding agent's loop.**

Single-language symbol indexers check types *within* one language. Most agent-introduced bugs in full-stack apps happen **across** boundaries:

1. **Backend API ↔ Frontend client** — an Axum route renames/removes a JSON field, changes a path parameter, or a status code while the TypeScript `fetch`/Axios/React Query caller still expects the old shape.
2. **Database schema ↔ Application queries** — a SQL migration drops or renames a column still referenced in raw SQL strings or ORM queries.
3. **Environment & config ↔ Runtime code** — a `.env.example` / `docker-compose.yml` key is renamed or missing while `std::env::var(...)` / `process.env.*` reads the old key.

`seam-mcp` runs invisibly inside Claude Code (and any stdio MCP harness). Every time the agent edits a file, a `PostToolUse` hook incrementally re-indexes just that file in SQLite and prints a concise warning **only if a cross-boundary contract breaks** — zero output when clean, so it wastes zero context tokens.

## Quickstart

```bash
# From a fresh repo you want to guard:
mkdir seam-mcp && cd seam-mcp && git init
# ...or clone this repo, then test the plugin live inside it:
claude --plugin-dir .
```

## Install

**Option 1 — Claude Code plugin (recommended, 2 commands):**

```bash
/plugin marketplace add astitvagarhewal-star/seam-mcp
/plugin install seam-mcp
```

This wires up the MCP stdio server (`.mcp.json`), the `PostToolUse` hook (`hooks/hooks.json`), and the `seam-guard` skill in one shot.

**Option 2 — prebuilt release binary** (attached to the [v0.1.0 GitHub release](https://github.com/astitvagarhewal-star/seam-mcp/releases), linux-x64):

```bash
curl -L -o seam-mcp https://github.com/astitvagarhewal-star/seam-mcp/releases/download/v0.1.0/seam-mcp-linux-x64
chmod +x seam-mcp && sudo mv seam-mcp /usr/local/bin/
seam-mcp verify --root .   # one-shot CI check
```

**Option 3 — from source:**

```bash
cargo install --path crates/seam-mcp   # installs `seam-mcp` (~12 MB static-ish release binary)
seam-mcp serve                        # MCP stdio server
seam-mcp hook-post-edit               # PostToolUse hook (reads hook JSON on stdin)
seam-mcp verify                       # one-shot CLI check (handy for CI)
```

To test the plugin live inside this repo without installing anything: `claude --plugin-dir .`

## MCP tools

| Tool | What it does |
|------|--------------|
| `verify_seams(paths?, severity?)` | Scan repo (or given paths), match producers↔consumers, return structured mismatches with exact `file:line` on both sides: `MISSING_ENDPOINT`, `FIELD_REMOVED`, `TYPE_MISMATCH`, `SCHEMA_COLUMN_DRIFT`, `MISSING_ENV_KEY`, `ORPHAN_ENV_VAR`. |
| `trace_seam(query, file?)` | Given an endpoint path, JSON field, SQL table/column, or env var, return every producer and consumer across all languages — the full blast radius before editing. |
| `find_dead_contracts(scope?)` | Unused backend routes (zero frontend callers), `fetch` calls targeting non-existent routes, `.env` keys never read in code. |
| `seam_map()` | Compact, token-efficient architectural summary of all detected cross-language boundaries. |

## Hook behavior

`hooks/hooks.json` fires `seam-mcp hook-post-edit` on `PostToolUse` for `Write|Edit|MultiEdit`. The hook:

- reads Claude Code's hook JSON payload from stdin, extracts the edited file path,
- re-indexes only that file in SQLite (blake3 hash — unchanged files are skipped in microseconds),
- checks only the seams connected to that file,
- **prints nothing and exits 0 when clean**; when a seam broke, prints a <10-line actionable warning naming both files, line numbers, and the exact mismatched field/key.

The `skills/seam-guard` skill teaches the agent to `trace_seam` before renaming routes/fields/columns/env vars, to fix hook warnings immediately, and to run `verify_seams` as the final gate.

## Architecture

```
seam-mcp/
├── .claude-plugin/          # plugin.json + marketplace.json (manifests only)
├── .mcp.json                # stdio server registration (${CLAUDE_PLUGIN_ROOT})
├── hooks/hooks.json         # PostToolUse on Write|Edit|MultiEdit
├── skills/seam-guard/       # auto-activating guard skill
├── scripts/run-seam.sh      # launcher: prebuilt binary, else cargo build --release
├── crates/
│   ├── seam-core/           # Contract IR, tree-sitter extractors, SQLite cache, diff engine
│   └── seam-mcp/            # clap CLI + rmcp stdio server + hook runner
├── examples/broken-fullstack/  # Axum + React/TS + SQL + .env fixture with deliberate bugs
└── PLAN.md                  # 30-day roadmap
```

Pipeline: `ignore`-walk (respects `.gitignore`) → per-file tree-sitter/line parsing → normalized
`ContractNode`s (Route / JsonField / Column / EnvKey producers; FetchCall / SqlRef / EnvRead consumers)
in SQLite keyed by blake3 file hash → seam diff engine → mismatches with `file:line` on both sides.

```mermaid
flowchart LR
    A[agent edits a file] --> B[PostToolUse hook<br/>seam-mcp hook-post-edit]
    B --> C[blake3 hash check<br/>skip if unchanged]
    C --> D[tree-sitter / regex extractor<br/>for that one file]
    D --> E[(SQLite .seam/seam.db<br/>nodes + edges, delete+reinsert per file)]
    E --> F[diff engine: producers vs consumers<br/>per seam touched by the file]
    F -->|clean| G[print nothing, exit 0<br/>zero tokens wasted]
    F -->|broken| H[<10-line warning:<br/>kind + file:line on both sides]
    F --> I[MCP tools: verify_seams<br/>trace_seam, find_dead_contracts, seam_map]
```

## How it works

**The IR.** Every interesting construct becomes a `ContractNode { kind, lang, file, line, name, shape, detail }`:

| Side | Kinds | Examples |
|------|-------|----------|
| producers | `Route`, `JsonField`, `Column`, `EnvKey` | Axum `#[get("/api/orders/{id}")]`, Serde/Pydantic/Go-struct fields, `CREATE TABLE`/Prisma/Drizzle columns, `.env` + compose keys |
| consumers | `FetchCall`, `SqlRef`, `EnvRead` | `fetch`/axios/React Query calls, raw SQL strings in Rust (`sqlx::query!`), Python, Go; `std::env::var`, `process.env.*`, `os.Getenv` |

**Extractors** (tree-sitter where a grammar exists, regex for SQL/env/Prisma): Rust (Axum + Serde + sqlx macros), TypeScript/TSX (fetch, axios incl. `axios.create` aliases, React Query, Express, Drizzle, interfaces/type aliases), Python (FastAPI/Flask decorators incl. `<id>` params, Pydantic, `os.environ`, SQL strings), Go (`net/http` routes, struct `json:` tags, `os.Getenv`, SQL strings), Prisma schema, SQL DDL, `.env*`/compose.

**Route normalization.** `{id}`, `${id}`, `:id`, `<id>` and `*` path segments all normalize to `*`, so `GET /api/orders/{id}` (Axum) matches `fetch(`/api/orders/${id}`)` (TS) and `@app.get("/api/orders/<int:id>")` (Flask).

**Incremental indexing.** The repo walk uses the `ignore` crate (respects `.gitignore`, skips `target/`, `node_modules/`, `.seam/`, `.git/`). Each file is hashed with blake3; unchanged files are skipped in microseconds, changed files are deleted+reinserted in SQLite. A full cold index of a medium repo takes ~150ms; a warm `verify` runs in ~5ms.

**The diff engine.** Producers are matched to consumers per seam (route → fetch calls, struct → interface, column → SQL refs, env key → reads) and compared field-by-field across languages (`string`↔`String`↔`str`↔`string`, `number`↔`f64`↔`int`, etc. via a per-language `json_type` mapping). Mismatches are emitted with severity (`error`/`warning`) and exact `file:line` on both sides: `MISSING_ENDPOINT`, `FIELD_REMOVED`, `TYPE_MISMATCH`, `SCHEMA_COLUMN_DRIFT`, `MISSING_ENV_KEY`, `ORPHAN_ENV_VAR`.

## Demo

Run the included fixture (Axum backend + React/TS frontend + SQL migration + `.env`, with 4 deliberate cross-boundary bugs):

```bash
scripts/demo.sh
```

Sample output of `seam-mcp verify --root examples/broken-fullstack` (4 seeded error-level bugs + orphan warnings):

```
seam-mcp: 8 mismatch(es)
[FIELD_REMOVED] error `OrderResponse.totalAmount` has no matching field in backend struct `OrderResponse`
  producer: backend/src/models.rs:4   consumer: frontend/src/api.ts:8
[MISSING_ENDPOINT] error DELETE /api/orders/* targets no backend route
  consumer: frontend/src/api.ts:19
[MISSING_ENV_KEY] error code reads env var `API_KEY` but it is not defined in .env/.env.example/docker-compose
  consumer: backend/src/main.rs:14
[SCHEMA_COLUMN_DRIFT] error SQL references `users.name` but that column is not in the schema
  producer: migrations/002_drop_name.sql:2   consumer: backend/src/db.rs:3
[ORPHAN_ENV_VAR] warning env key `LEGACY_FEATURE_FLAG` is defined but never read in code ...
```

And the hook behavior on top of that: a breaking edit (e.g. the frontend fetching a route the
backend never defined) makes `hook-post-edit` print a <10-line warning with `file:line` on both
sides, while editing a file in a healthy repo prints **nothing** and exits 0.

## Development

```bash
cargo test                 # unit + integration tests (fixture-driven)
cargo run -p seam-mcp -- verify --root examples/broken-fullstack
```

See [PLAN.md](PLAN.md) for the 30-day roadmap and [examples/broken-fullstack](examples/broken-fullstack) for a fixture with 4 deliberate cross-boundary bugs.

## License

MIT
