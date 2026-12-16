# Seam MCP

[![astitvagarhewal-star/seam-mcp MCP server](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp/badges/score.svg)](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp)

A single-binary Rust MCP server, CLI, and agent skill suite that detects cross-boundary wire-contract drift across full-stack repositories in real time. Compatible with coding agents including Antigravity, Claude Code, Codex, Cursor, GitHub Copilot, and OpenCode.

> **Try it on Glama** — Browse [`seam-mcp` on Glama](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp) to review its tools and quality score, or test it online with the [MCP Inspector](https://glama.ai/mcp/inspector) before installing it locally.

## Prerequisites

`seam-mcp` runs locally over `stdio` with zero cloud dependencies or external API keys.

- **Rust Toolchain (`1.85+`) & C Compiler (`cc` / `clang` / `gcc`):** Required only when compiling from source (`cargo install`) for bundled SQLite and Tree-sitter grammars.
- **Security & resource limits:**
  - `.env` / `.env.example` files are parsed for **variable names only** — secret values are never stored in SQLite or returned to the model.
  - Repo paths from MCP, CLI filters, and hook payloads are sandboxed to the workspace root: `..` segments are rejected, symlink escapes are skipped rather than read, and the SQLite index lives in `.seam/` with owner-only permissions (dir `0700`, db `0600`).
  - Files larger than 1 MB are skipped before parsing; hook stdin is capped at 1 MiB; tool output is sanitized for control characters and bounded in length.
  - All scanning is local, offline, and lightweight (Tree-sitter for Rust/TS/JS/Python/Go, regex for SQL/Prisma/env/YAML).

## Client Configuration

Add the `seam-mcp` server to your agent below (or use [Quick Start #1](#1-ask-your-agent-to-install-easiest) to have your agent configure it automatically). Every stdio client must pass the `serve` subcommand.

<details>
<summary><strong>Antigravity</strong> — <code>~/.gemini/config/mcp_config.json</code></summary>

Add to `~/.gemini/config/mcp_config.json` (global), then verify under **Customizations → Installed → MCP Servers** (or `/mcp` in the CLI):

```json
{
  "mcpServers": {
    "seam-mcp": {
      "command": "seam-mcp",
      "args": ["serve"]
    }
  }
}
```

</details>

<details>
<summary><strong>Claude Code</strong> — <code>claude mcp add</code></summary>

```bash
claude mcp add --transport stdio seam-mcp --scope user -- seam-mcp serve
```

Verify with `claude mcp list` or `/mcp` inside a session.

</details>

<details>
<summary><strong>Codex</strong> — <code>~/.codex/config.toml</code></summary>

Add to `~/.codex/config.toml`:

```toml
[mcp_servers.seam-mcp]
command = "seam-mcp"
args = ["serve"]
```

</details>

<details>
<summary><strong>Cursor</strong> — <code>~/.cursor/mcp.json</code></summary>

Add to `~/.cursor/mcp.json` (global) or `.cursor/mcp.json` (project):

```json
{
  "mcpServers": {
    "seam-mcp": {
      "command": "seam-mcp",
      "args": ["serve"]
    }
  }
}
```

</details>

<details>
<summary><strong>OpenCode</strong> — <code>opencode.json</code></summary>

Add to `~/.config/opencode/opencode.json` (global) or project `opencode.json`:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "seam-mcp": {
      "type": "local",
      "command": ["seam-mcp", "serve"],
      "enabled": true
    }
  }
}
```

</details>

<details>
<summary><strong>VS Code / GitHub Copilot</strong> — <code>.vscode/mcp.json</code> (or user <code>mcp.json</code>)</summary>

```json
{
  "servers": {
    "seam-mcp": {
      "type": "stdio",
      "command": "seam-mcp",
      "args": ["serve"]
    }
  }
}
```

</details>

## Quick Start

### 1. Ask Your Agent to Install (Easiest)

Paste this prompt into your coding agent (Antigravity, Claude Code, Codex, Cursor, GitHub Copilot, OpenCode, etc.):

```text
Install seam-mcp from https://github.com/astitvagarhewal-star/seam-mcp for this coding agent (globally). Read the repository's README.md and use the recommended installation method for my platform, register the seam-mcp stdio server in my MCP config, and run seam_map on this workspace to verify the setup.
```

> [!TIP]
> Swap `(globally)` for `(in this workspace only)` if you want project-scoped registration, or ask your agent to install the `seam-guard` skill into your workspace skills directory.

### 2. Install via CLI

This repository packages the `seam-mcp` binary (`crates/seam-mcp`), the static analysis engine (`crates/seam-core`), and the `seam-guard` agent skill (`skills/seam-guard`). Choose whichever installation method fits your workflow:

#### Option A — Build and install the binary (`cargo install`, universal)

Works across Antigravity, Claude Code, Codex, Cursor, GitHub Copilot, OpenCode, and any MCP-compatible client:

```bash
# Install the seam-mcp binary into ~/.cargo/bin
cargo install --git https://github.com/astitvagarhewal-star/seam-mcp seam-mcp

# Verify the binary is on your PATH
seam-mcp --help
```

#### Option B — Install as a Claude Code plugin (includes post-edit guard hook)

Installs the MCP server, the `seam-guard` skill, and the automatic file-mutation hook (`hooks/hooks.json`) in one step:

```bash
/plugin marketplace add astitvagarhewal-star/seam-mcp
/plugin install seam-mcp
```

> [!IMPORTANT]
> Ensure `~/.cargo/bin` is in your shell `PATH` before starting your editor or CLI agent so `command: "seam-mcp"` resolves without requiring an absolute binary path.

| Platform | MCP Config Location | `seam-guard` Skill Path | Live Post-Edit Hook |
| :--- | :--- | :--- | :--- |
| **Antigravity / Gemini CLI** | `~/.gemini/config/mcp_config.json` | `~/.gemini/skills/seam-guard/` | Run `verify_seams` via skill |
| **Claude Code** | `claude mcp add` / `.mcp.json` | `.claude-plugin/` (auto-loaded) | Native (`hooks/hooks.json`) |
| **Codex** | `~/.codex/config.toml` | `.agents/skills/seam-guard/` | Run `verify_seams` via skill |
| **Cursor** | `~/.cursor/mcp.json` | `.cursor/rules/` or `.agents/skills/` | Run `verify_seams` via skill |
| **GitHub Copilot / VS Code** | `.vscode/mcp.json` | `.github/skills/seam-guard/` | Run `verify_seams` via skill |
| **OpenCode** | `opencode.json` | `.opencode/skills/seam-guard/` | Run `verify_seams` via skill |

### 3. Platform-Specific & Manual Setup

Expand your platform below for native plugin/skill commands or workspace-local installation:

<details>
<summary><strong>Claude Code</strong> — local clone & plugin verification</summary>

If you cloned the repository locally and want to test changes before publishing:

```bash
git clone https://github.com/astitvagarhewal-star/seam-mcp.git
cargo build --release --workspace
claude --plugin-dir ./seam-mcp
```

> [!NOTE]
> The bundled `PostToolUse` hook in `hooks/hooks.json` incrementally re-indexes modified source files in SQLite and notifies the agent immediately if an edit breaks an existing wire contract. Warnings are printed only for errors touching the edited file; clean edits produce empty stdout.

</details>

<details>
<summary><strong>OpenCode / Codex / Cursor</strong> — portable <code>seam-guard</code> skill copy</summary>

Copy `skills/seam-guard` into your agent's local skills folder so your agent automatically runs contract verification after backend, schema, or frontend edits:

```bash
# OpenCode
mkdir -p .opencode/skills && cp -R skills/seam-guard .opencode/skills/seam-guard

# Codex / Cursor / Universal Agent Skills standard
mkdir -p .agents/skills && cp -R skills/seam-guard .agents/skills/seam-guard
```

> [!TIP]
> Ensure `seam-mcp` is registered in your agent's MCP config (see [Client Configuration](#client-configuration)) so the `seam-guard` skill can invoke `verify_seams` and `trace_seam`.

</details>

## Available Tools & CLI

### MCP Tools (`seam-mcp serve`)

Core static-analysis tools exposed over MCP `stdio` and backed by `seam-core`'s Tree-sitter extractors and incremental SQLite contract graph. Tool results are returned as pretty-printed JSON in a text content block.

| Tool | Parameters | Description | Prompt Example |
| :--- | :--- | :--- | :--- |
| `verify_seams` | `paths?: string[]`, `severity?: "error" \| "warning"` | Indexes the repo (or scans on demand) and flags `MISSING_ENDPOINT`, `FIELD_REMOVED`, `TYPE_MISMATCH`, `SCHEMA_COLUMN_DRIFT`, `MISSING_ENV_KEY`, and `ORPHAN_ENV_VAR` with exact `file:line` pointers on both sides. | `"Run verify_seams on this repository and list every breaking contract mismatch with file paths."` |
| `trace_seam` | `query: string`, `file?: string` | Computes the full upstream/downstream blast radius for an API route, JSON field, SQL `table.column`, or environment key across services. | `"Use trace_seam on the users table before I drop the name column."` |
| `find_dead_contracts` | `scope?: string` | Lists backend routes with zero frontend callers (`unused_route`), frontend fetch calls targeting non-existent routes (`fetch_without_route`), and `.env`/compose keys never read in code (`unused_env_key`). | `"Run find_dead_contracts to find backend endpoints the frontend never calls."` |
| `seam_map` | none | Returns a compact map of the `api_frontend`, `schema_sql`, and `env_config` boundaries with producer/consumer counts, example nodes, and totals per node kind. | `"Generate a seam_map of this workspace so we can inspect all service boundaries."` |

All `paths` / `file` / `scope` filters must stay inside the workspace root; traversal segments (`..` using `/` or `\`) are rejected.

### CLI Subcommands

| Command | Description |
| :--- | :--- |
| `seam-mcp serve` | Run the MCP server over stdio (workspace root = current working directory, canonicalized). |
| `seam-mcp verify --root <path> [--paths <p1,p2>] [--severity error\|warning] [--json]` | One-shot verification for CI/scripts. Exits 0 even when mismatches are reported; mismatches are printed (or emitted as JSON). |
| `seam-mcp hook-post-edit` | One-shot Claude Code `PostToolUse` hook. Reads a JSON payload (`cwd`, `tool_input.file_path` or `tool_input.edits[].file_path`) from stdin, incrementally re-indexes only the edited files, and prints a short warning only when an error touches an edited file. Clean edits print nothing; diagnostics go to stderr. |

`scripts/run-seam.sh` is a convenience launcher used by the demo: it resolves `seam-mcp` from `PATH`, then `target/release`, then `target/debug`, and never auto-builds.

### Supported Extractors (`seam-core`)

| Boundary Layer | Languages & Formats | Extracted Contract Primitives |
| :--- | :--- | :--- |
| **Backend Services** | Rust, Python, Go, TypeScript/JavaScript | HTTP routes (Axum attributes + chained routers, Actix `web::resource`, FastAPI/Flask, Go `net/http`/gin/echo, Express, Next.js App Router handlers), JSON DTO fields with Serde/Pydantic rename rules, SQL strings / `sqlx` macros |
| **Frontend Clients** | TypeScript / JavaScript | `fetch` / `axios` / React Query endpoints, Express routes, Drizzle `pgTable` columns, expected response interfaces/types (including `Readonly<...>`/intersections) |
| **Runtime Validators** | TypeScript / JavaScript (Zod v3/v4, Valibot v1) | `z.object` / `v.object` schema fields, optional/nullable traits, arrays, enums, nested objects, plain schema references, `.extend` / `.pick` / `.omit` and `v.partial` / `v.pick` / `v.omit` |
| **Data & Schemas** | SQL migrations, Prisma | Tables and columns (`CREATE TABLE`, `ALTER TABLE ADD/DROP/RENAME COLUMN`), column types, `@map`/`@@map`; constraints and Prisma relation fields are ignored |
| **Schema Contracts** | GraphQL SDL (`.graphql` / `.gql`), OpenAPI 3.x / Swagger 2.0 (`openapi.*` / `swagger.*`, or any JSON/YAML root declaring `openapi`/`swagger`), Protobuf (`.proto`, proto2 & proto3) | GraphQL definitions and fields, OpenAPI properties with `required` / `nullable` optionality, `$ref` targets and `format` normalization, Protobuf messages/nested messages/enums/oneof/maps, scalar and well-known type normalization |
| **Configuration** | `.env` / `.env.example`, `docker-compose*.yml` | Variable key names referenced across backend/frontend/compose boundaries (values omitted; quoted keys, `export`, and inline compose map/list forms supported) |
| **Env Reads** | Rust, TypeScript/JavaScript, Python, Go | `std::env::var`/`var_os`, `env!`/`option_env!`, `process.env`, `os.getenv`/`os.environ`, `os.Getenv`/`os.LookupEnv` |

JSON field names are compared exactly on the wire (camelCase vs snake_case drift is real contract drift); SQL/Prisma column names are normalized lowercase, and Prisma column ↔ TypeScript interface matching supports snake_case/camelCase conversion.

### GraphQL SDL

Every `type`, `input`, `interface`, `enum`, `scalar`, `union`, and `extend type` definition in `.graphql`/`.gql` files is indexed. Object fields are named `Type.field`; the containing definition kind is stored as the shape and the normalized type as the detail:

| GraphQL type | Normalized detail |
| :--- | :--- |
| `ID`, `String`, `UUID`, `Date`, `DateTime`, `Email`, `URL` | `string` |
| `Int`, `Float`, `BigInt`, `Long`, `Decimal` | `number` |
| `Boolean` | `boolean` |
| `JSON`, `JSONObject` | `object` |
| `[T]`, `[T!]!`, nested lists | `unknown[]` (canonical `array`) |
| `Customer`, enum names, custom scalars | name preserved for cross-schema tracing |

Non-null markers (`T!`) are stripped; optionality is already carried by `Option<T>` / `T | null` / `?` in the other extractors. Descriptions, comments, field arguments, directives, and default values are skipped without being mistaken for fields. `enum` definitions contribute both the member set (`A|B|C`) and per-value nodes.

### OpenAPI / Swagger

Both JSON and YAML documents are supported without extra dependencies. Schemas are read from `components.schemas` (OpenAPI 3.x) or `definitions` (Swagger 2.0):

- Properties listed in a schema's `required` array are non-optional; everything else is emitted with a ` | null` suffix, matching the other languages' optionality convention. `nullable: true` and OpenAPI 3.1 `type: ["string", "null"]` also produce ` | null`.
- `$ref` properties keep the referenced schema name (e.g. `#/components/schemas/Address` → `Address`) so references stay traceable across files.
- `format` refines the wire primitive: `uuid`, `date-time`, `email` → `string`; `int32`, `int64`, `float`, `double` → `number`.
- `allOf` members are merged (including `$ref` members), so composed schemas expose the full field set. `description` block scalars, `example`, and other metadata keys are ignored.

### Protobuf

`.proto` files (proto2 and proto3) are parsed without a compiler or external dependency. `message`, nested `message`, `enum`, and field declarations become contract nodes; `service`, `rpc`, `option`, `reserved`, `extensions`, imports, and comments are skipped.

| Protobuf type | Normalized detail |
| :--- | :--- |
| `string`, `bytes`, `google.protobuf.Timestamp`, `Duration`, `FieldMask`, `StringValue`, `BytesValue` | `string` |
| `int32`/`int64`/`uint32`/`uint64`/`sint*`/`fixed*`/`sfixed*`, `float`, `double`, numeric wrappers | `number` |
| `bool`, `google.protobuf.BoolValue` | `boolean` |
| `google.protobuf.Struct`, `google.protobuf.Any`, `google.protobuf.Value`, `map<K, V>` | `object` |
| `google.protobuf.ListValue` | `unknown[]` |
| `repeated T` | `T[]` (`unknown[]` for scalars) |
| message / enum references | reference name preserved |

Nested messages are qualified (`Outer.Inner`, with fields named `Outer.Inner.field`). Enums contribute both the member list (`PENDING|PAID|SHIPPED`) and per-value nodes. `optional` fields and every `oneof` member carry the ` | null` optionality suffix; a `oneof` group also gets its own node whose detail lists its members.

### Zod & Valibot Runtime Schemas

Runtime validators in TypeScript/JavaScript files are indexed next to static `interface`/`type` declarations, so a codebase that abandoned TypeScript types for runtime schemas is still covered. The schema symbol comes from the declaration (`export const UserSchema = z.object(...)`), the schema node's shape is `zod` or `valibot`, and fields are named `UserSchema.field`.

Supported APIs:

- **Zod v3/v4:** `z.object`, `z.strictObject`, `z.looseObject`; `.optional()`, `.nullable()`, `.nullish()`, `.default(...)`; `z.array(...)` and chained `.array()`; `z.enum([...])`, `z.nativeEnum(...)`; `z.iso.datetime()`, `z.iso.date()`, `z.iso.time()`, `z.uuid()`; `z.string()`, `z.number()`, `z.bigint()`, `z.boolean()`, `z.date()`; `z.coerce.*`; `.extend(...)`, `.pick(...)`, `.omit(...)`.
- **Valibot v1:** `v.object`, `v.strictObject`, `v.looseObject`; `v.optional`, `v.nullable`, `v.nullish`, `v.undefinedable`; `v.array`, `v.picklist`, `v.enum`; `v.pipe(...)` (actions are ignored, optional traits are honored); `v.string`, `v.number`, `v.bigint`, `v.boolean`, `v.date`; `v.partial(...)`, `v.pick(...)`, `v.omit(...)`.

Optional/nullable/nullish fields and members of a partial schema receive the ` | null` suffix. Nested object validators become `object`, arrays become `unknown[]`, and a bare schema identifier (for example `address: AddressSchema`) is preserved as a named reference. Ordinary `const` values are not treated as schemas.

### Inline Suppression (`seam-ignore`)

Mark fields that are intentionally outside the wire contract (password hashes, internal tokens, debug-only columns) so they never produce drift noise. Add a `seam-ignore` directive in a comment:

```typescript
export interface User {
  id: number;
  password_hash: string; // seam-ignore
  // seam-ignore
  internal_token: string;
  email: string;
}
```

```rust
pub struct User {
    pub id: u64,
    pub password_hash: String, // seam-ignore
    // seam-ignore
    #[serde(rename = "token")]
    pub token: String,
    pub email: String,
}
```

```python
class User(BaseModel):
    id: int
    password_hash: str  # seam-ignore
    # seam-ignore
    password_salt: str
    email: str
```

```sql
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  password_hash TEXT, -- seam-ignore
  email TEXT
);
```

```proto
message User {
  string id = 1;
  string password_hash = 2; // seam-ignore
  string email = 3;
}
```

Semantics:

- An inline directive suppresses the contract node anchored to that line (field, property, column, enum value).
- A standalone comment containing `seam-ignore` suppresses its own line **and** the next line, which covers Rust attributes above a field and multi-line declarations.
- Directives are recognized only inside real comments (`//`, `#`, `--`, `/*`), never inside string literals; `#[...]`/`#![...]` Rust attributes are not comments.
- Supported across TypeScript/JavaScript (including Zod/Valibot runtime schemas), Rust, Python (Pydantic, `TypedDict`, `@dataclass`), Go struct tags, SQL DDL/migrations, GraphQL SDL, OpenAPI YAML, and Protobuf `.proto` files.

## Verification & Demo Fixture

The repository includes an intentionally broken polyglot workspace in `examples/broken-fullstack/` (a Rust/Axum backend, TypeScript API client, and SQL migrations, including `002_drop_name.sql` which drops a column still selected by the backend). It seeds 4 errors (`FIELD_REMOVED`, `MISSING_ENDPOINT`, `MISSING_ENV_KEY`, `SCHEMA_COLUMN_DRIFT`) plus 4 `ORPHAN_ENV_VAR` warnings.

A second, extraction-focused fixture in `examples/multi-format-contracts/` pairs a Protobuf `Order` schema with Zod and Valibot equivalents; the extractor test suite indexes both layers and asserts the normalized field contracts.

mcp-name: io.github.astitvagarhewal-star/seam-mcp

```bash
git clone https://github.com/astitvagarhewal-star/seam-mcp.git
cd seam-mcp
cargo test --workspace
cargo build --release --workspace   # scripts/run-seam.sh needs a prebuilt binary
bash scripts/demo.sh
```
