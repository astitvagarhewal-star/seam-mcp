# Seam MCP

[![astitvagarhewal-star/seam-mcp MCP server](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp/badges/score.svg)](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp)

A single-binary Rust MCP server and agent skill suite that detects cross-boundary wire-contract drift across full-stack repositories in real time. Compatible with coding agents including Antigravity, Claude Code, Codex, Cursor, GitHub Copilot, and OpenCode.

> **Try it on Glama** — Browse [`seam-mcp` on Glama](https://glama.ai/mcp/servers/astitvagarhewal-star/seam-mcp) to review its tools and quality score, or test it online with the [MCP Inspector](https://glama.ai/mcp/inspector) before installing it locally.

## Prerequisites

`seam-mcp` runs locally over `stdio` with zero cloud dependencies or external API keys.

- **Rust Toolchain (`1.85+`) & C Compiler (`cc` / `clang` / `gcc`):** Required only when compiling from source (`cargo install`) for bundled SQLite and Tree-sitter grammars.
- **Security Guarantee:** `seam-mcp` parses `.env` files for **variable names only** to match cross-service configuration contracts—secret values are never stored in SQLite or returned to the model.

Add the `seam-mcp` server for your agent below (or use [Quick Start #1](#1-ask-your-agent-to-install-easiest) to have your agent configure it automatically):

<details>
<summary><strong>Antigravity</strong> — <code>~/.gemini/config/mcp_config.json</code></summary>

Add to `~/.gemini/config/mcp_config.json` (global), then verify under **Customizations → Installed → MCP Servers** (or `/mcp` in the CLI):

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

</details>

<details>
<summary><strong>Claude Code</strong> — <code>claude mcp add</code></summary>

```bash
claude mcp add --transport stdio seam-mcp --scope user -- seam-mcp
```

Verify with `claude mcp list` or `/mcp` inside a session.

</details>

<details>
<summary><strong>Codex</strong> — <code>~/.codex/config.toml</code></summary>

Add to `~/.codex/config.toml`:

```toml
[mcp_servers.seam-mcp]
command = "seam-mcp"
args = []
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
      "args": []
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
  "$schema": "[https://opencode.ai/config.json](https://opencode.ai/config.json)",
  "mcp": {
    "seam-mcp": {
      "type": "local",
      "command": ["seam-mcp"],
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
      "args": []
    }
  }
}
```

</details>

## Quick Start

### 1. Ask Your Agent to Install (Easiest)

Paste this prompt into your coding agent (Antigravity, Claude Code, Codex, Cursor, GitHub Copilot, OpenCode, etc.):

```text
Install seam-mcp from [https://github.com/astitvagarhewal-star/seam-mcp](https://github.com/astitvagarhewal-star/seam-mcp) for this coding agent (globally). Read the repository's README.md and use the recommended installation method for my platform, register the seam-mcp stdio server in my MCP config, and run seam_map on this workspace to verify the setup.
```

> [!TIP]
> Swap `(globally)` for `(in this workspace only)` if you want project-scoped registration, or ask your agent to install the `seam-guard` skill into your workspace skills directory.

### 2. Install via CLI

This repository packages the `seam-mcp` binary (`crates/seam-mcp`), the static analysis engine (`crates/seam-core`), and the `seam-guard` agent skill (`skills/seam-guard`). Choose whichever installation method fits your workflow:

#### Option A — Build and install the binary (`cargo install`, universal)

Works across Antigravity, Claude Code, Codex, Cursor, GitHub Copilot, OpenCode, and any MCP-compatible client:

```bash
# Install the seam-mcp binary into ~/.cargo/bin
cargo install --git [https://github.com/astitvagarhewal-star/seam-mcp](https://github.com/astitvagarhewal-star/seam-mcp) seam-mcp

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
git clone [https://github.com/astitvagarhewal-star/seam-mcp.git](https://github.com/astitvagarhewal-star/seam-mcp.git)
cargo build --release --workspace
claude --plugin-dir ./seam-mcp
```

> [!NOTE]
> The bundled `PostToolUse` hook in `hooks/hooks.json` incrementally re-indexes modified source files in SQLite and notifies the agent immediately if an edit breaks an existing wire contract.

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
> Ensure `seam-mcp` is registered in your agent's MCP config (see [Prerequisites](#prerequisites)) so the `seam-guard` skill can invoke `verify_seams` and `trace_seam`.

</details>

## Available Tools

### Contract Verification & Topology (`seam-mcp`)

Core static-analysis tools exposed over MCP `stdio` and backed by `seam-core`'s Tree-sitter extractors and incremental SQLite contract graph.

| Tool | Description | Prompt Example |
| :--- | :--- | :--- |
| `verify_seams` | Compares extracted producers and consumers across boundaries to flag missing fields, type mismatches, nullability drift, and broken `.env` bindings. | `"Run verify_seams on this repository and list every breaking contract mismatch with file paths."` |
| `trace_seam` | Computes the full upstream and downstream blast radius for an API route, database table, struct/interface, or environment key across services. | `"Use trace_seam on the users table before I drop the name column."` |
| `find_dead_contracts` | Identifies orphaned backend endpoints, unreferenced SQL columns, dead frontend API calls, and unused environment variables. | `"Run find_dead_contracts to find backend endpoints the frontend never calls."` |
| `seam_map` | Generates a high-level architectural map of all detected service boundaries, active language extractors, and contract edges in the workspace. | `"Generate a seam_map of this workspace so we can inspect all service boundaries."` |

### Supported Extractors (`seam-core`)

| Boundary Layer | Languages & Formats | Extracted Contract Primitives |
| :--- | :--- | :--- |
| **Backend Services** | Rust, Python, Go, TypeScript | HTTP routes, path/query params, request/response structs & DTOs |
| **Frontend Clients** | TypeScript | `fetch` / API client endpoints, expected response interfaces |
| **Data & Schemas** | SQL migrations, Prisma | Tables, columns, nullability constraints, foreign keys, `ALTER` / `DROP` migrations |
| **Configuration** | `.env` / `.env.example` | Variable key names referenced across backend/frontend/compose boundaries (values omitted) |

## Verification & Demo Fixture

The repository includes an intentionally broken polyglot workspace in `examples/broken-fullstack/` (a Rust backend, TypeScript API client, and SQL migration `002_drop_name.sql` that drops a column still expected by the API layer):

 mcp-name: io.github.astitvagarhewal-star/seam-mcp
 
```bash
git clone [https://github.com/astitvagarhewal-star/seam-mcp.git](https://github.com/astitvagarhewal-star/seam-mcp.git)
cd seam-mcp
cargo test --workspace
bash scripts/demo.sh
```
