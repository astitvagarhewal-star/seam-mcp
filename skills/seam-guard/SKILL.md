---
name: seam-guard
description: Guard cross-boundary wire contracts (API routes/JSON fields, SQL columns, env vars) when editing full-stack code. Use seam-mcp's trace_seam before renaming any of them, fix PostToolUse drift warnings immediately, and run verify_seams as the final gate before finishing multi-file edits.
---

# seam-guard

`seam-mcp` watches the seams between layers of a full-stack repo. Available MCP tools are `verify_seams`, `trace_seam`, `find_dead_contracts`, and `seam_map`.

## Before editing a contract — trace it first

Before renaming or altering any of these, call `trace_seam` to see every producer and consumer (the full blast radius):

- an API route (e.g. `trace_seam` with `query: "/api/orders"`)
- a request/response DTO field (JSON field name)
- a database table or column (e.g. `users.name`)
- an environment variable key

Optionally pass `file` to `trace_seam` to restrict the trace to one repo-relative file. All paths must stay inside the workspace root (`..` is rejected).

## When a PostToolUse hook prints a seam warning

The hook output names both files, the line numbers, and the exact mismatched field/key/route. The hook only prints **error** mismatches touching the edited file (`FIELD_REMOVED`, `MISSING_ENDPOINT`, `SCHEMA_COLUMN_DRIFT`, `MISSING_ENV_KEY`); warnings (`TYPE_MISMATCH`, `ORPHAN_ENV_VAR`) are surfaced by `verify_seams`/`find_dead_contracts`. Fix the paired consumer or producer file immediately in your next turn — do not move on to new work with a broken seam.

## Before finishing multi-file full-stack edits

Run `verify_seams` as the final gate. It returns `{ "count": N, "mismatches": [...] }` with `MISSING_ENDPOINT`, `FIELD_REMOVED`, `TYPE_MISMATCH`, `ORPHAN_ENV_VAR`, `SCHEMA_COLUMN_DRIFT`, `MISSING_ENV_KEY`, and exact `file:line` pointers on both sides. Use optional `paths` (repo-relative files/dirs) or `severity: "error" | "warning"` to narrow the check. If `count` is 0, all seams are intact; otherwise fix every reported mismatch before concluding.

If MCP tools are unavailable, run the same check from a terminal: `seam-mcp verify --root . --severity error` (add `--json` for machine-readable output or `--paths <p1,p2>` to scope it).

## When in doubt

- `find_dead_contracts` lists backend routes with zero callers (`unused_route`), `fetch` calls to non-existent routes (`fetch_without_route`), and `.env`/compose keys never read in code (`unused_env_key`); pass `scope` to restrict to a repo-relative path.
- `seam_map` gives a compact map of every detected cross-language boundary (`api_frontend`, `schema_sql`, `env_config`) with counts and examples.
