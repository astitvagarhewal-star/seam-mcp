---
name: seam-guard
description: Guard cross-boundary wire contracts (API routes/JSON fields, SQL columns, env vars) when editing full-stack code. Use seam-mcp's trace_seam before renaming any of them, fix PostToolUse drift warnings immediately, and run verify_seams as the final gate before finishing multi-file edits.
---

# seam-guard

`seam-mcp` watches the seams between layers of a full-stack repo. Follow these rules:

## Before editing a contract — trace it first

Before renaming or altering any of these, call `trace_seam` to see every producer and consumer (the full blast radius):

- an API route (e.g. `trace_seam` with `/api/orders`)
- a request/response DTO field (JSON field name)
- a database table or column
- an environment variable key

## When a PostToolUse hook prints a seam warning

The hook output names both files, the line numbers, and the exact mismatched field/key/route. Fix the paired consumer or producer file immediately in your next turn — do not move on to new work with a broken seam.

## Before finishing multi-file full-stack edits

Run `verify_seams` as the final gate. If it reports mismatches (`MISSING_ENDPOINT`, `FIELD_REMOVED`, `TYPE_MISMATCH`, `ORPHAN_ENV_VAR`, `SCHEMA_COLUMN_DRIFT`, `MISSING_ENV_KEY`), fix them before concluding. When the output is empty, all seams are intact.

## When in doubt

- `find_dead_contracts` lists routes with zero callers, `fetch` calls to non-existent routes, and `.env` keys never read in code.
- `seam_map` gives a compact map of every detected cross-language boundary in the repo.
