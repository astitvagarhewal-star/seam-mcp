# Security Policy

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Report privately via **GitHub Security Advisories**:

1. Go to the repository's **Security** tab → **Advisories** → **Report a vulnerability**, or
2. Open https://github.com/astitvagarhewal-star/seam-mcp/security/advisories/new

Include a description of the issue, the affected version/commit, and a
reproduction if you have one. You can expect an acknowledgement within 72
hours and a status update as we triage. We will credit reporters in the
release notes unless you prefer otherwise.

## Security Guarantees

seam-mcp is a **local-only** tool: an MCP server speaking JSON-RPC over stdio
and a PostToolUse hook. It never opens a network listener, never sends data
anywhere, and never executes code from the repos it scans.

Specific guarantees:

- **Workspace path sandboxing** — every incoming path (MCP tool arguments, hook
  payload `file_path`s) is canonicalized (`std::fs::canonicalize`) and rejected
  if it resolves outside the workspace root. Repo walking never follows
  symlinks, so symlink loops are impossible.
- **Key-only `.env` extraction** — from `KEY=value` lines only the `KEY` is
  kept; the value is dropped before the IR node is constructed. `.env` values
  are never written to the SQLite index (`.seam/seam.db`) and never returned
  in MCP tool responses or hook output. This is pinned by an automated test
  that scans the raw database bytes for a canary secret.
- **Payload hygiene** — strings that can end up in MCP responses or SQLite are
  stripped of ASCII control characters and length-bounded, and files larger
  than 1MB are skipped before parsing, so a malicious repo cannot inject
  control sequences or oversized snippets into agent context (prompt-injection
  mitigation).
- **Secrets in this repo** — none. Never commit real `.env` values; CI does not
  have access to any credentials for this project.

## Supported Versions

| Version | Supported |
| ------- | --------- |
| latest release (v0.1.x) | ✅ |
| older | ❌ |
