# seam-mcp

[![CI](https://github.com/astitvagarhewal-star/seam-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/astitvagarhewal-star/seam-mcp/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.85%2B-orange.svg)](https://www.rust-lang.org)
[![Protocol](https://img.shields.io/badge/MCP-stdio-black.svg)](https://modelcontextprotocol.io)

`seam-mcp` is a single-binary Rust Model Context Protocol (MCP) server that detects cross-boundary wire-contract drift across full-stack repositories in real time. Using Tree-sitter static extraction and an incremental SQLite contract graph, it indexes API routes, request/response payloads, database schemas, and environment variables across **TypeScript, Rust, Python, Go, SQL, Prisma, and `.env`**, alerting AI coding agents (Claude Code, Gemini CLI, Cursor, Codex, and OpenCode) the moment a backend, migration, or frontend edit breaks a shared contract.

---

## Prerequisites

- **Rust Toolchain:** Rust `1.85+` and `cargo` (required only if building from source; prebuilt binaries have zero runtime dependencies).
- **C Compiler (`cc` / `clang` / `gcc`):** Required during source compilation for bundled `rusqlite` and Tree-sitter C grammars.
- **MCP-Compatible Client:** Claude Code, Gemini CLI, Cursor, Codex CLI, OpenCode, or Claude Desktop.
- **Zero Cloud Keys Required:** `seam-mcp` runs 100% locally over `stdio` with no external API keys or telemetry.

> **Security Note:** Never commit `.env` files or API secrets to version control. `seam-mcp` extracts environment variable **names only** for contract matching and never persists or transmits secret values.

---

## Quickstart

### 1. Agent-Assisted Install (Recommended)

Paste this prompt directly into **Claude Code**, **Gemini CLI**, **Cursor**, **Codex**, or **OpenCode** to build `seam-mcp` and register it in your workspace MCP configuration:

```text
Install [https://github.com/astitvagarhewal-star/seam-mcp](https://github.com/astitvagarhewal-star/seam-mcp) via `cargo install --git [https://github.com/astitvagarhewal-star/seam-mcp](https://github.com/astitvagarhewal-star/seam-mcp) seam-mcp`, register `seam-mcp` as a stdio MCP server in my active MCP config, and run `seam_map` on this workspace to verify the installation.
```

**Claude Code Native Plugin (Includes Post-Edit Guard Hook & `seam-guard` Skill):**

```bash
/plugin marketplace add astitvagarhewal-star/seam-mcp
/plugin install seam-mcp
```

### 2. Source Build & Manual MCP Configuration

Install the binary via Cargo:

```bash
cargo install --git [https://github.com/astitvagarhewal-star/seam-mcp](https://github.com/astitvagarhewal-star/seam-mcp) seam-mcp
```

Add `seam-mcp` to your MCP client configuration (`claude_desktop_config.json`, `.cursor/mcp.json`, `~/.gemini/settings.json`, or `opencode.json`):

```json
{
  "mcpServers": {
    "seam-mcp": {
      "command": "seam-mcp",
      "args": []
    }
  }
}
```

---

## Capabilities & Tool Reference

| Tool | Description | Example Agent Prompt |
| :--- | :--- | :--- |
| `verify_seams` | Compares extracted producers and consumers across boundaries to flag missing fields, type mismatches, nullability drift, and broken env bindings. | `"Run verify_seams on this repo and list every breaking contract mismatch."` |
| `trace_seam` | Computes the full upstream/downstream blast radius for an endpoint, database table, model, or environment key across services. | `"Use trace_seam on the users table before I drop the name column."` |
| `find_dead_contracts` | Identifies orphaned backend routes, unused SQL columns, unreferenced TypeScript fetch clients, and dead `.env` keys. | `"Run find_dead_contracts to find endpoints the frontend never calls."` |
| `seam_map` | Generates a high-level architectural topology of all detected service boundaries, language extractors, and contract edges in the repository. | `"Generate a seam_map of this workspace so we can see all service boundaries."` |

---

## Architecture & Engineering Guarantees

```text
+-------------------------------------------------------------------------+
|                        Polyglot Workspace Files                         |
|   TypeScript  |  Rust  |  Python  |  Go  |  SQL  |  Prisma  |  .env     |
+------------------------------------+------------------------------------+
                                     |  Tree-sitter AST Extractors
                                     v
+-------------------------------------------------------------------------+
|                 crates/seam-core :: Normalized Contract IR              |
|        Canonical Types  ·  Route Signatures  ·  Schema & Env Keys       |
+------------------------------------+------------------------------------+
                                     |  Incremental Hash Cache (SQLite)
                                     v
+-------------------------------------------------------------------------+
|               crates/seam-core :: Graph Store & Diff Engine             |
|              db.rs (SQLite)  <----->  diff.rs (Drift Analyzer)          |
+------------------------------------+------------------------------------+
                                     |  JSON-RPC over stdio
                                     v
+-------------------------------------------------------------------------+
|               crates/seam-mcp :: MCP Server & Lifecycle Hook            |
|   verify_seams · trace_seam · find_dead_contracts · seam_map · hook.rs  |
+-------------------------------------------------------------------------+
```

- **Sub-Second Incremental Indexing:** File-level digests persisted in SQLite (`seam-core::db`) ensure post-edit lifecycle hooks re-parse only modified files.
- **Deterministic Static Analysis:** Powered by Tree-sitter grammars rather than LLM heuristics—zero hallucinated endpoints, zero token cost during indexing.
- **Single-Binary Footprint:** Compiles to one native binary (`seam-mcp`) with zero Python, Node.js, or Docker runtime dependencies.
- **Performance-Gated CI:** Regression latency thresholds are enforced directly in `crates/seam-mcp/tests/perf_gate.rs`.

---

## Try the Broken Full-Stack Demo

The repository includes an intentionally broken polyglot fixture in `examples/broken-fullstack/` (a Rust backend, a TypeScript client, and a SQL migration `002_drop_name.sql` that drops a column still expected by the API layer):

```bash
git clone [https://github.com/astitvagarhewal-star/seam-mcp.git](https://github.com/astitvagarhewal-star/seam-mcp.git)
cd seam-mcp
cargo test --workspace
bash scripts/demo.sh
```

---

## Contributing

Contributions—especially new Tree-sitter extractors (OpenAPI, GraphQL, Protobuf) and cross-language type-coercion rules—are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for local test commands and fixture guidelines.

## License

Released under the [MIT License](LICENSE).
