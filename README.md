<div align="center">

# seam-mcp

**Stop AI coding agents from silently breaking API, frontend, SQL, and `.env` contracts — in 7ms.**
Single-binary Rust · local SQLite · zero cloud or API keys.

[![Release](https://img.shields.io/github/v/release/astitvagarhewal-star/seam-mcp?style=for-the-badge&logo=github)](https://github.com/astitvagarhewal-star/seam-mcp/releases)
[![crates.io](https://img.shields.io/crates/v/seam-mcp?style=for-the-badge&logo=rust)](https://crates.io/crates/seam-mcp)
[![CI](https://img.shields.io/github/actions/workflow/status/astitvagarhewal-star/seam-mcp/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white)](https://github.com/astitvagarhewal-star/seam-mcp/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=for-the-badge&logo=opensourceinitiative&logoColor=white)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.85%2B-orange?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![MCP Registry](https://img.shields.io/badge/MCP_Registry-io.github.astitvagarhewal--star%2Fseam--mcp-2ea043?style=for-the-badge)](https://registry.modelcontextprotocol.io/)
[![GitHub Stars](https://img.shields.io/github/stars/astitvagarhewal-star/seam-mcp?style=for-the-badge&logo=github)](https://github.com/astitvagarhewal-star/seam-mcp/stargazers)
[![Glama MCP server](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp/badges/score.svg)](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp)

The exact terminal output below is reproduced from [`examples/polyglot-commerce/`](examples/polyglot-commerce/) — no generated asset needed. Also listed on [Glama](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp).

</div>

## The 3-second problem

An agent renames a JSON field, drops a SQL column in a migration, or reads an env var nobody defined. TypeScript still compiles. Rust still compiles. CI stays green — until production.

```text
backend/src/models.rs         pub total_amount: f64,        → JSON wire key `total_amount`
frontend/src/api.ts           totalAmount: number;          → expects `totalAmount`  ✗ FIELD_REMOVED
migrations/002_drop_name.sql  ALTER TABLE users DROP COLUMN name;
backend/src/db.rs             "SELECT id, name FROM users …" → selects dropped `name`  ✗ SCHEMA_COLUMN_DRIFT
```

Grounded in [`examples/broken-fullstack/`](examples/broken-fullstack/) — run `seam-mcp verify --root examples/broken-fullstack` to catch all 4 seeded errors plus 4 orphan-env warnings.

**The fix is one command (exact output from the built binary on [`examples/polyglot-commerce/`](examples/polyglot-commerce/)):**

```bash
$ seam-mcp verify --root examples/polyglot-commerce
seam-mcp: 4 mismatch(es)
[FIELD_REMOVED] error `Order.total` field `total` has no matching field in backend struct `Order` or Prisma schema
  producer: go-gateway/types.go:11 (Order)
  consumer: frontend/src/schemas.ts:17 (Order.total)
  expected: field `Order.total` present on both sides
  actual: missing in matching field on the other side
  fix: Add the field to matching field on the other side, or remove the stale reference; if only the naming differs, add a serde `#[serde(rename = ...)]` / Prisma `@map(...)` mapping (confidence: high)
[MISSING_ENV_KEY] error code reads env var `STRIPE_API_KEY` but it is not defined in .env/.env.example/docker-compose
  consumer: rust-service/src/models.rs:31 (STRIPE_API_KEY)
  expected: `STRIPE_API_KEY` defined in .env/.env.example/docker-compose
  actual: `STRIPE_API_KEY` is read in code but never defined
  fix: Define `STRIPE_API_KEY=` in `.env.example` / compose config (never commit real secrets), or remove the read at rust-service/src/models.rs:31 (confidence: high)
[TYPE_MISMATCH] warning `Order.coupon_code` nullability drift: backend `*string` vs frontend `string`
  producer: go-gateway/types.go:17 (Order.coupon_code)
  consumer: frontend/src/schemas.ts:20 (Order.coupon_code)
  expected: *string
  actual: string
  fix: Align optionality: either accept `null`/optional on the consumer side or make the backend field non-nullable (confidence: medium)
[TYPE_MISMATCH] warning `Order.total_cents` type drift: backend `int64` vs frontend `string`
  producer: go-gateway/types.go:19 (Order.total_cents)
  consumer: frontend/src/schemas.ts:23 (Order.total_cents)
  expected: int64
  actual: string
  fix: Align the wire type for `Order.total_cents` on both sides (e.g. serialize as a string, or convert at the boundary) (confidence: medium)
```

> `verify` exits `0` by default even when mismatches are printed. Since `v0.2.1`, `--fail-on <none|error|warning>` (default `none`) evaluates after `--paths`/`--severity` filtering and exits `1` when a printed report meets the threshold (`error` means any error remains; `warning` means any mismatch remains). Earlier `v0.2.0` releases do not recognize `--fail-on`; gate `v0.2.0` CI with the printed count or `--json`. Warm verify measured ~6.8ms in the release perf gate; the first cold index takes ~210ms on these fixtures.

## Quick Start

### 1. Prebuilt binary (recommended)

Installs the latest GitHub Release archive after verifying its published SHA-256 (Linux x64, macOS arm64/x64, Windows x64; `~/.local/bin` default, no root):

```bash
curl -fsSL https://raw.githubusercontent.com/astitvagarhewal-star/seam-mcp/main/scripts/install.sh | sh
```

Pin a version or change the install directory:

```bash
curl -fsSL https://raw.githubusercontent.com/astitvagarhewal-star/seam-mcp/main/scripts/install.sh | SEAM_VERSION=0.2.1 sh
curl -fsSL https://raw.githubusercontent.com/astitvagarhewal-star/seam-mcp/main/scripts/install.sh | INSTALL_DIR="$HOME/.local/bin" sh
```

If `~/.local/bin` is not on your `PATH`, add it (`export PATH="$HOME/.local/bin:$PATH"`) and verify with `seam-mcp --version`.

### 2. Cargo

Works on any Rust-supported platform (universal fallback). `crates.io` publishes `0.2.1`, which adds `--fail-on`:

```bash
cargo install seam-mcp
```

To install a specific release tag from source instead:

```bash
cargo install --git https://github.com/astitvagarhewal-star/seam-mcp --tag v0.2.1 seam-mcp
```

### 3. Claude Code plugin (Option B — includes post-edit guard hook)

Installs the MCP server, the `seam-guard` skill, and the automatic `PostToolUse` file-mutation hook in one step. The marketplace name in `.claude-plugin/marketplace.json` is `seam-mcp-marketplace`:

```bash
claude plugin marketplace add astitvagarhewal-star/seam-mcp
claude plugin install seam-mcp@seam-mcp-marketplace
```

Or from inside a Claude Code session:

```text
/plugin marketplace add astitvagarhewal-star/seam-mcp
/plugin install seam-mcp@seam-mcp-marketplace
```

Verify with `claude mcp list` or `/mcp`. Ensure `~/.cargo/bin` or `~/.local/bin` (whichever holds `seam-mcp`) is on `PATH` before starting Claude Code.

### 4. OpenCode / Codex / Cursor / Antigravity / VS Code Copilot

Register the stdio server (every client must pass the `serve` subcommand):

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
<summary><strong>Codex</strong> — <code>~/.codex/config.toml</code></summary>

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
<summary><strong>Antigravity</strong> — <code>~/.gemini/config/mcp_config.json</code></summary>

Add to `~/.gemini/config/mcp_config.json`, then verify under **Customizations → Installed → MCP Servers** (or `/mcp` in the CLI):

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
<summary><strong>VS Code / GitHub Copilot</strong> — <code>.vscode/mcp.json</code></summary>

Add to `.vscode/mcp.json` (or user `mcp.json`):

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

<details>
<summary><strong>Portable <code>seam-guard</code> skill copy</strong></summary>

Copy `skills/seam-guard` into your agent's local skills folder so it runs contract verification after backend, schema, or frontend edits:

```bash
# OpenCode
mkdir -p .opencode/skills && cp -R skills/seam-guard .opencode/skills/seam-guard

# Codex / Cursor / Universal Agent Skills standard
mkdir -p .agents/skills && cp -R skills/seam-guard .agents/skills/seam-guard
```

</details>

> **Source builds only:** Rust 1.85+ and a C compiler (`cc` / `clang` / `gcc`) are required for `cargo install` because SQLite and Tree-sitter grammars are bundled; prebuilt binaries need neither.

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
| `seam-mcp verify --root <path> [--paths <p1,p2>] [--severity error\|warning] [--fail-on none\|error\|warning] [--json]` | One-shot verification for CI/scripts. Exits `0` by default even when mismatches are printed. Since `v0.2.1`, `--fail-on error` / `--fail-on warning` (default `none`) exits `1` when a post-filter match is printed; `v0.2.0` has no `--fail-on` and always exits `0`. |
| `seam-mcp hook-post-edit` | One-shot Claude Code `PostToolUse` hook. Reads a JSON payload (`cwd`, `tool_input.file_path` or `tool_input.edits[].file_path`) from stdin, incrementally re-indexes only the edited files, and prints a short warning only when an error touches an edited file. Clean edits print nothing; diagnostics go to stderr. |

### CI exit codes (`--fail-on`, v0.2.1+)

As of `v0.2.1`, `--fail-on <none|error|warning>` (default `none`) is evaluated after `--paths`/`--severity` filtering:

```bash
seam-mcp verify --root . --fail-on error   # exit 1 if any error-severity mismatch remains
seam-mcp verify --root . --fail-on warning # exit 1 if any mismatch remains
```

On `v0.2.0` or earlier, `verify` always exits `0`; gate CI by parsing the printed count or `--json` output instead.

`scripts/run-seam.sh` is a convenience launcher used by the demo: it resolves `seam-mcp` from `PATH`, then `target/release`, then `target/debug`, and never auto-builds.

### SARIF output (`--format sarif`, GitHub Code Scanning)

`seam-mcp verify` emits SARIF v2.1.0 JSON for GitHub Code Scanning and other SARIF consumers. `--format sarif` runs after the `--paths` / `--severity` filters and prints the document to stdout before any `--fail-on` non-zero exit code, so CI can both upload the report and gate the build. `--json` and `--format json` keep emitting the existing diagnostic array; an explicit `--format` wins over the legacy `--json` flag.

```bash
seam-mcp verify --root . --format sarif --fail-on error > seam.sarif || true
```

Each result sets the stable `ruleId` (`FIELD_REMOVED`, `MISSING_ENV_KEY`, `TYPE_MISMATCH`, ...), the SARIF `level` (`error` / `warning`), a workspace-relative forward-slash `artifactLocation.uri` with `region.startLine` for the consumer/primary site, and `relatedLocations` for the producer/other side. A clean repository emits `"results": []`.

Minimal GitHub Actions upload:

```yaml
- name: Install seam-mcp
  run: curl -fsSL https://raw.githubusercontent.com/astitvagarhewal-star/seam-mcp/main/scripts/install.sh | sh
- name: Verify and emit SARIF
  run: seam-mcp verify --root . --format sarif --fail-on error > seam.sarif || true
- name: Upload SARIF to GitHub Code Scanning
  uses: github/codeql-action/upload-sarif@v3
  with:
    sarif_file: seam.sarif
```

### Supported Extractors (`seam-core`)

13 extractor modules in `crates/seam-core/src/extract/` cover 16+ languages/formats:

| Boundary Layer | Languages & Frameworks | Extracted Contract Primitives |
| :--- | :--- | :--- |
| **Rust Backends** | Axum, Actix Web, `std::env`, `sqlx`, Serde, Validator, Diesel, SeaORM | Axum route macros + chained routers, Actix `web::resource`, handler response-shape fields, Serde structs (`rename`, `rename_all` snake/camel/kebab/Pascal/screaming, `skip`, `flatten`), `#[validate]`/`validator` structs, Diesel `table!` and SeaORM `DeriveEntityModel` columns, `std::env::var`/`var_os`, `env!`/`option_env!`, SQL strings and `sqlx::query*!` macros |
| **Python Backends** | FastAPI, Flask, Pydantic v2, `TypedDict`, `@dataclass`, SQLAlchemy 2.0/legacy, Django ORM, Tortoise ORM | Route decorators, Pydantic/`TypedDict`/dataclass fields with `alias`/`serialization_alias`/`alias_generator`, SQLAlchemy `Mapped[...]`/`mapped_column`/`Column`/`declarative_base` tables, Django model fields (`null`, `db_column`, `db_table`, FK/OneToOne, `AutoField`), Tortoise `Meta.table` fields, `os.getenv`/`os.environ`, inline SQL strings |
| **Go Backends** | `net/http`, gin, echo, GORM, sqlc, Ent | Route registrations (`HandleFunc`, `r.GET`/`POST`/…), structs with `json:"..."` tags, embedded structs (cycle-safe), GORM/sqlc/Ent model columns and nullability, `os.Getenv`/`os.LookupEnv`, SQL strings |
| **Kotlin / JVM Backends** | Kotlin (`.kt`) data/value/regular classes and objects | Primary-constructor and body `val`/`var` properties with raw types, nullability (`String?`, `List<T>?`), generics (`List<OrderItem>`, `Map<String, Int>`), and defaults; `// seam-ignore` suppression. `.kts` build scripts and `@SerializedName`/`@Json` wire renames are not yet honored |
| **Swift / Apple & Vapor** | Swift (`.swift`) `struct`/`class`/`actor` `Codable`/`Decodable`/`Encodable` models | Stored `let`/`var` properties with raw types, optionality (`String?`, `[Item]?`), collection sugar (`[OrderItem]`, `[String: Int]`) and generics (`Array<Item>`, `Dictionary<String, Int>`), defaults, and `// seam-ignore` suppression. Method locals and closure types are best-effort; custom `CodingKeys` wire renames are not yet honored |
| **TypeScript / JavaScript** | Express, Next.js App Router, `fetch`/`axios`/React Query, TS interfaces, Drizzle, Kysely, Zod v3/v4, Valibot v1 | Route handlers and Express routes, `fetch`/`axios`/React Query endpoints, interfaces/type aliases (including `Readonly<...>`, `Pick`/`Omit`/`Partial`, intersections), Drizzle `pgTable`/`mysqlTable`/`sqliteTable` columns + enums, Kysely `Database` interface tables and `Generated<T>`/`ColumnType<...>` wrappers, `process.env`, Zod/Valibot runtime schemas, SQL strings |
| **Runtime Validators** | Zod v3/v4, Valibot v1 | `z.object`/`z.strictObject`/`z.looseObject` and `v.object`/`v.strictObject`/`v.looseObject` fields, optional/nullable/nullish/default traits, arrays, enums, nested objects, plain schema references, `.extend` (inline or referenced schema) / `.merge` / `.pick` / `.omit` / `.partial` chains, Valibot `v.pipe`, `v.partial`/`v.pick`/`v.omit` |
| **SQL DDL & Migrations** | PostgreSQL, MySQL, SQLite migrations (`.sql`) | `CREATE TABLE [IF NOT EXISTS]` columns with full type/constraint detail, `CREATE TYPE ... AS ENUM`, `ALTER TABLE ... ADD/DROP [COLUMN]`, `RENAME [COLUMN]`, `RENAME TO`, `ALTER [COLUMN] TYPE`, `SET/DROP NOT NULL`, MySQL `MODIFY`/`CHANGE`, `DROP TABLE`; statements are replayed in source order so later migrations update table state. Quoted/schema-qualified identifiers, inline comments, dollar-quoted bodies, and composite constraints are handled |
| **Prisma** | `schema.prisma` | `model` tables/columns with type detail, `@map` column overrides and `@@map` table overrides; relation fields and block attributes are skipped |
| **GraphQL SDL** | `.graphql` / `.gql` | `type`/`input`/`interface` fields, `enum` member lists + per-value nodes, `scalar`/`union` definitions, `extend type`, scalar and list normalization |
| **OpenAPI / Swagger** | OpenAPI 3.x / Swagger 2.0 in JSON or YAML (`openapi.*`/`swagger.*` or content-sniffed documents) | `components.schemas` / `definitions` properties with `required`/`nullable`/`type: [T, "null"]` optionality, `$ref` target names, `format` normalization, merged `allOf` members |
| **Protobuf** | `.proto` (proto2 & proto3) | `message`/nested messages, fields, maps, repeated fields, `oneof` groups, `enum` member lists + per-value nodes, optionality suffixes, scalar and well-known type normalization |
| **JSON Schema** | Draft-07, 2019-09, 2020-12 (`.schema.json`, `*.jsonschema.json`, content-sniffed `.json`) | `properties`/`required` optionality, `$defs`/`definitions`, `$ref` target names, `allOf` merging, `anyOf`/`oneOf` nullability, enum inference, `format` normalization, root naming from `title`/`$id`/filename |
| **Avro** | `.avsc` / `.avro` | `record` fields with union/nullability handling, logical types, nested records, enums, fixed, arrays, maps; qualified names shortened for matching |
| **Configuration** | `.env` / `.env.example`, `docker-compose*.yml` | Variable key names referenced across backend/frontend/compose boundaries (values omitted; quoted keys, `export`, and inline compose map/list forms supported) |
| **Env Reads** | Rust, TypeScript/JavaScript, Python, Go | `std::env::var`/`var_os`, `env!`/`option_env!`, `process.env`, `os.getenv`/`os.environ`, `os.Getenv`/`os.LookupEnv` |

Format-only extractors (GraphQL, Protobuf, OpenAPI, JSON Schema/Avro) dispatch by path/content ahead of the language table. Every extractor runs through the unified `ContractExtractor` registry, and all emitted nodes pass through `ContractNode::new` normalization (control-character stripping and length caps). Malformed, truncated, deeply nested, unicode, and NUL-containing inputs are bounded and must never panic — the extractor suite includes 50 adversarial/fuzz tests across every language and format plus canonical-type fuzzing. JSON field names are compared exactly on the wire (camelCase vs snake_case drift is real contract drift); SQL/Prisma column names are normalized lowercase, and Prisma column ↔ TypeScript interface matching supports snake_case/camelCase conversion.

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

### SQL DDL & Migration Replay

SQL files are parsed with a comment- and string-aware tokenizer plus a statement walker — no regex guessing over `--` comments, quoted strings, or dollar-quoted function bodies. Migrations are replayed in source order so table/column state follows real schema history:

- `CREATE TABLE [IF NOT EXISTS]` emits `table.column` nodes with shape `present` and the full column definition as detail (type, `NOT NULL`, defaults, inline keys/FKs). Quoted (`"..."`, `` `...` ``, `[...]`), schema-qualified (`analytics.events`), and multi-line definitions are supported; composite `PRIMARY KEY`/`UNIQUE`/`FOREIGN KEY`/`CHECK` constraints are skipped.
- `CREATE TYPE name AS ENUM (...)` emits an `enum` node plus `name.value` `enum_value` nodes, matching the GraphQL/Protobuf convention.
- `ALTER TABLE ... ADD [COLUMN] [IF NOT EXISTS]`, `DROP [COLUMN] [IF EXISTS]`, `RENAME [COLUMN] old TO new`, `RENAME TO new_table`, `ALTER [COLUMN] ... TYPE`, `SET NOT NULL` / `DROP NOT NULL`, and MySQL `MODIFY` / `CHANGE [COLUMN]` update replayed column details.
- `DROP TABLE [IF EXISTS] t [, ...] [CASCADE|RESTRICT]` removes columns and emits a dropped table marker; multi-action `ALTER TABLE` statements apply every action.
- `seam-ignore` works on `CREATE TABLE` lines, `ALTER` column actions, `CREATE TYPE` values, and `DROP TABLE` statements.

### ORM Model Extractors

ORM model declarations are indexed as schema column producers alongside SQL migrations, so you can drop Python/Go/Rust/TypeScript ORM models into a repo and still catch drift against the database schema and wire DTOs:

- **TypeScript — Drizzle:** `pgTable`, `mysqlTable`, `sqliteTable` columns (including schema-qualified builders, explicit column-name arguments, type annotations, arrays, numeric precision, enums via `pgEnum`/`mysqlEnum`). `.notNull()`, `.primaryKey()`, `.default()`, `.references()`, `.unique()`, and `.check()` chains preserve nullability/type details; the third table-argument index callback is ignored.
- **TypeScript — Kysely:** `Database` interfaces (inline table mappings or referenced row interfaces, type aliases) become columns; `Generated<T>` and `ColumnType<Select, Insert, Update>` wrappers unwrap to the canonical type, nullable unions/arrays are preserved.
- **Python — SQLAlchemy:** 2.0 declarative `Mapped[...]` + `mapped_column(...)` and legacy `declarative_base` + `Column(...)` models, `__tablename__` overrides, explicit column names, FK/`ForeignKey` columns, special column types, multi-line definitions, and nullability overrides. Relationship fields are skipped.
- **Python — Django / Tortoise:** Django model fields map to canonical types with `null` vs `blank` semantics, `db_column`/`db_table` (`Meta.db_table`) overrides, `ForeignKey`/`OneToOneField` id columns, `AutoField` non-null primary keys, and `ManyToManyField`/reverse relations skipped. Tortoise models honor `Meta.table` and field types.
- **Go — GORM / sqlc / Ent:** structs without JSON tags are recognized as ORM model columns (including GORM `gorm:"column:..."`/type tags, sqlc/Ent model fields and nullability), in addition to standard `json:"..."` tag structs.
- **Rust — Diesel / SeaORM:** Diesel `table! { ... }` macros (schema prefixes, `#[sql_name]` overrides, nullable/array/pg types, missing PK list, nested `Nullable<...>`) and SeaORM `DeriveEntityModel` structs (`#[sea_orm(table_name = ...)]`, `#[sea_orm(column_name = ...)]`, `#[sea_orm(column_type = ...)]`, nullable attrs, `Option<T>`/collection inference). `#[serde(skip)]` and SeaORM's `#[sea_orm(ignore)]` suppress fields.
- **Rust — Serde / Validator:** Serde structs honor container/field `rename`, every `rename_all` style (including directional `rename_all(serialize/deserialize = ...)`), `skip`/`skip_serializing`, and `flatten` (promoting flattened struct fields, with shadowing and cycle protection). Structs with only `#[validate]`/Validator attributes are also extracted.

### JSON Schema & Avro

JSON Schema and Avro `.avsc` files share one dependency-free JSON parser with comment skipping for `seam-ignore` directives and line tracking:

- **JSON Schema:** recognizes `.schema.json`, `*.jsonschema.json`, names containing `json-schema`/`jsonschema`, content sniffed by `$schema`, and schema-like `.json` files. Draft-07 `definitions` and 2019-09/2020-12 `$defs` become schema nodes; root schemas are named from `title`, `$id`, or the file name. `required` controls optionality (non-required properties get ` | null`), as do `nullable: true`, `type: ["string", "null"]`, nullable enums, and `anyOf`/`oneOf` null branches. `$ref` keeps the referenced schema name, `allOf` merges properties and `required` lists (with cycle protection), and `format` refines primitives (`uuid`/`date-time`/`email` → `string`, `int64`/`float`/`double` → `number`).
- **Avro `.avsc`:** named `record` declarations emit `Record.field` nodes (`long`/`int` → `number`, `string`/`bytes` → `string`, `boolean`, arrays/maps/objects). Unions containing `"null"` add ` | null`; nested records are emitted and referenced by short name; qualified names (`com.acme.Order`) are shortened for matching. `enum`, `fixed`, `array`, `map`, and `logicalType` wrappers are understood, with default-null fields not forcing extra nullability. Malformed/truncated documents and deep unions are bounded and never panic.

### Zod & Valibot Runtime Schemas

Runtime validators in TypeScript/JavaScript files are indexed next to static `interface`/`type` declarations, so a codebase that abandoned TypeScript types for runtime schemas is still covered. The schema symbol comes from the declaration (`export const UserSchema = z.object(...)`), the schema node's shape is `zod` or `valibot`, and fields are named `UserSchema.field`.

Supported APIs:

- **Zod v3/v4:** `z.object`, `z.strictObject`, `z.looseObject`; `.optional()`, `.nullable()`, `.nullish()`, `.default(...)`; `z.array(...)` and chained `.array()`; `z.enum([...])`, `z.nativeEnum(...)`; `z.iso.datetime()`, `z.iso.date()`, `z.iso.time()`, `z.uuid()`; `z.string()`, `z.number()`, `z.bigint()`, `z.boolean()`, `z.date()`; `z.coerce.*`; `.extend(...)` (inline object or referenced schema), `.merge(...)` (inline or referenced schema), `.pick(...)`, `.omit(...)`, `.partial()`, including chained combinations and `.strict()`/`.passthrough()`.
- **Valibot v1:** `v.object`, `v.strictObject`, `v.looseObject`; `v.optional`, `v.nullable`, `v.nullish`, `v.undefinedable`; `v.array`, `v.picklist`, `v.enum`; `v.pipe(...)` (actions are ignored, optional traits are honored); `v.string`, `v.number`, `v.bigint`, `v.boolean`, `v.date`; `v.partial(...)`, `v.pick(...)`, `v.omit(...)`.

Optional/nullable/nullish fields and members of a partial schema receive the ` | null` suffix. Nested object validators become `object`, arrays become `unknown[]`, and a bare schema identifier (for example `address: AddressSchema`) is preserved as a named reference. Ordinary `const` values are not treated as schemas. Schema fields support `seam-ignore` comments inside the object literal.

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

```go
type User struct {
	ID           string `json:"id"`
	PasswordHash string `json:"password_hash"` // seam-ignore
	Email        string `json:"email"`
}
```

```graphql
type User {
  id: ID!
  passwordHash: String! # seam-ignore
  email: String!
}
```

```yaml
# openapi.yaml
components:
  schemas:
    User:
      type: object
      properties:
        id:
          type: string
        passwordHash:
          type: string # seam-ignore
```

Semantics:

- **Comment forms:** directives are recognized inside `//` / `/* ... */` (TypeScript/JavaScript, Rust, Go, Prisma, GraphQL, JSON-with-comments), `#` (Python, `.env`, docker-compose/YAML, Ruby-style config), `--` (SQL), and `/* ... */` (SQL, proto). A standalone directive comment also works on its own line regardless of the language's comment marker.
- **Inline directive:** suppresses the contract node anchored to that line (field, property, column, enum value, schema record/definition, message/enum declaration, `DROP TABLE`, `ALTER` action).
- **Standalone directive:** a comment-only line containing `seam-ignore` suppresses its own line **and** the next line. This covers Rust attributes stacked above a field (`// seam-ignore` followed by `#[serde(rename = ...)]`), multi-line column/field declarations, and GraphQL/Protobuf declarations.
- Directives are recognized only inside real comments, never inside string literals (e.g. `label: "foo // seam-ignore"` still emits the field); `#[...]`/`#![...]` Rust attributes are not comments, and quoted SQL identifiers/strings are skipped by the comment scanner.
- Supported extractors: TypeScript/JavaScript (interfaces, Express/Next routes, Zod/Valibot runtime schemas, Drizzle columns/enums, Kysely tables/columns), Rust (Serde/Validator structs and fields, SeaORM entities/fields, Diesel `table!` tables/columns), Python (Pydantic/`TypedDict`/`@dataclass`, SQLAlchemy, Django, Tortoise models), Go structs/ORM models, SQL DDL/migrations (`CREATE TABLE`/`ALTER`/`CREATE TYPE`/`DROP TABLE`), GraphQL SDL (types, fields, enums, scalars/unions), OpenAPI JSON/YAML (schemas and properties), Protobuf (messages, fields, enums, enum values, oneofs), JSON Schema / Avro (definitions, records, fields), env/compose config (`.env` and docker-compose `environment:` keys — `KEY=v # seam-ignore`, or a standalone `# seam-ignore` on the line above), and Prisma models (`field String // seam-ignore`, or a standalone `// seam-ignore` above an `@map` field).

## Safety & Local-Only Guarantees

`seam-mcp` runs locally over `stdio` with zero cloud dependencies or external API keys.

- **`.env` secrecy:** `.env` / `.env.example` files are parsed for **variable names only** — secret values are never stored in SQLite or returned to tool/hook output (enforced by tests that scan raw DB bytes).
- **Path sandbox:** repo paths from MCP, CLI filters, and hook payloads are sandboxed to the workspace root: `..` segments are rejected, symlink escapes are skipped rather than read, and the SQLite index lives in `.seam/` with owner-only permissions (dir `0700`, db `0600`).
- **Resource bounds:** files larger than 1 MB are skipped before parsing; hook stdin is capped at 1 MiB; tool output is sanitized for control characters and bounded in length.
- **Offline analysis:** Tree-sitter for Rust/TS/JS/Python/Go, a comment/string-aware tokenizer + statement walker for SQL, and small dependency-free parsers for Prisma, env/compose, GraphQL, OpenAPI (JSON + YAML), Protobuf, JSON Schema, and Avro.

## Verification & Demo Fixture

The repository includes an intentionally broken polyglot workspace in `examples/broken-fullstack/` (a Rust/Axum backend, TypeScript API client, and SQL migrations, including `002_drop_name.sql` which drops a column still selected by the backend). It seeds 4 errors (`FIELD_REMOVED`, `MISSING_ENDPOINT`, `MISSING_ENV_KEY`, `SCHEMA_COLUMN_DRIFT`) plus 4 `ORPHAN_ENV_VAR` warnings.

A second, extraction-focused fixture in `examples/multi-format-contracts/` pairs a Protobuf `Order` schema with Zod and Valibot equivalents; the extractor test suite indexes both layers and asserts the normalized field contracts. `examples/monorepo-shared-types/` covers a shared-types monorepo package with a regression test asserting zero false positives.

### Polyglot Commerce Walkthrough (`examples/polyglot-commerce/`)

A third fixture models one `Order`/`OrderItem` contract across six services and five storage/transport formats:

| Path | Layer |
| :--- | :--- |
| `proto/orders.proto` | Canonical Protobuf contract (proto3) |
| `db/migrations/001_orders.sql` | PostgreSQL `CREATE TYPE order_status AS ENUM`, `orders` and `order_items` tables |
| `db/migrations/002_add_currency.sql` | `ALTER TABLE orders ADD COLUMN IF NOT EXISTS currency ...` migration replay |
| `rust-service/src/models.rs` | Serde structs + `std::env::var` reads + inline SQL query |
| `python-worker/models.py` | Pydantic `BaseModel` fields + `os.getenv` read |
| `go-gateway/types.go` | Structs with `json:"..."` tags + `os.Getenv` reads |
| `frontend/src/schemas.ts` | Zod runtime schemas matching the backend struct names |
| `.env.example` | Environment key contract |

It deliberately seeds four drifts (marked in file comments as `Deliberate drift #1`–`#4`):

1. **Renamed field (`FIELD_REMOVED`, error):** the contract/backends renamed `Order.total` to `total_amount`, but the frontend Zod schema still binds `Order.total`. SQL replay also shows `orders.total_amount` created by `001` and `currency` added by `002`.
2. **Nullability mismatch (`TYPE_MISMATCH`, warning):** `coupon_code` is nullable on the wire and in the schema (`optional string` in proto, `Option<String>` in Rust, `Optional[str]` in Python, `*string` in Go, nullable `TEXT` in SQL), while the frontend requires `coupon_code: z.string()`. It is reported as a nullability-drift warning under `TYPE_MISMATCH`.
3. **Missing env var (`MISSING_ENV_KEY`, error):** `rust-service/src/models.rs` reads `STRIPE_API_KEY`, which is absent from `.env.example`.
4. **Type mismatch (`TYPE_MISMATCH`, warning):** `Order.total_cents` is `int64` cents across Protobuf, SQL (`BIGINT`), Rust, Python, and Go, but the frontend schema declares `z.string()`.

The exact verified output is shown in [The 3-second problem](#the-3-second-problem). The fixture is exercised end to end by `polyglot_commerce_example_end_to_end_drift_verification` in `crates/seam-core/tests/extractors.rs`, which extracts every file, verifies normalized types and cross-format alignment (including the enum, migration replay, and ignored composite `UNIQUE` constraint), and checks the nullability drift across all four language representations.

### From source

```bash
git clone https://github.com/astitvagarhewal-star/seam-mcp.git
cd seam-mcp
cargo test --workspace
cargo build --release --workspace   # scripts/run-seam.sh needs a prebuilt binary
bash scripts/demo.sh
```

## Star History

[![Star History Chart](https://api.star-history.com/svg?repos=astitvagarhewal-star/seam-mcp&type=Date)](https://star-history.com/#astitvagarhewal-star/seam-mcp&Date)

## Contributing & License

See [`CONTRIBUTING.md`](CONTRIBUTING.md), [`SECURITY.md`](SECURITY.md), and [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). Licensed under [MIT](LICENSE).

mcp-name: io.github.astitvagarhewal-star/seam-mcp
