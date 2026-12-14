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

Install as a plugin from GitHub (2 commands):

```bash
/plugin marketplace add <your-username>/seam-mcp
/plugin install seam-mcp
```

Or run the binary directly:

```bash
cargo install --path crates/seam-mcp   # installs `seam-mcp`
seam-mcp serve                        # MCP stdio server
seam-mcp hook-post-edit               # PostToolUse hook (reads hook JSON on stdin)
seam-mcp verify                       # one-shot CLI check (handy for CI)
```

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

## Development

```bash
cargo test                 # unit + integration tests (fixture-driven)
cargo run -p seam-mcp -- verify --root examples/broken-fullstack
```

See [PLAN.md](PLAN.md) for the 30-day roadmap and [examples/broken-fullstack](examples/broken-fullstack) for a fixture with 4 deliberate cross-boundary bugs.

## License

MIT
