//! seam-mcp binary: `serve` (MCP stdio server), `hook-post-edit` (PostToolUse
//! hook), `verify` (one-shot CLI check for CI).

use clap::{Parser, Subcommand};
use seam_mcp::{hook, verify};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{ErrorData as McpError, ServerHandler, ServiceExt};
use rmcp::{model::*, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use seam_core::db::Store;
use seam_core::diff;
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "seam-mcp", version, about = "Cross-boundary wire-contract drift detector (MCP server + hook)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the MCP server over stdio
    Serve,
    /// PostToolUse hook: read Claude Code's hook JSON payload from stdin; print a
    /// warning only if the edit broke a cross-boundary contract (empty stdout when clean)
    HookPostEdit,
    /// One-shot seam verification (handy for CI)
    Verify(verify::VerifyArgs),
}

#[derive(Deserialize, JsonSchema)]
pub struct VerifySeamsParams {
    /// Restrict the scan to these repo-relative paths
    pub paths: Option<Vec<String>>,
    /// Filter by severity: "error" or "warning"
    pub severity: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct TraceSeamParams {
    /// Endpoint path, JSON field, SQL table.column, or env var to trace
    pub query: String,
    /// Optionally restrict to one repo-relative file
    pub file: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct DeadContractsParams {
    /// Optionally restrict to a repo-relative path scope
    pub scope: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct SeamMapParams {}

fn internal(e: anyhow::Error) -> McpError {
    McpError::internal_error(format!("{e:#}"), None)
}

fn json_result<T: serde::Serialize>(v: &T) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(
        serde_json::to_string_pretty(v).unwrap_or_else(|_| "{}".to_string()),
    )])
}

#[derive(Clone)]
pub struct SeamServer {
    root: PathBuf,
}

#[tool_router]
impl SeamServer {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn store(&self) -> Result<Store, McpError> {
        Store::open(&self.root).map_err(internal)
    }

    fn nodes(&self) -> Result<Vec<seam_core::ir::ContractNode>, McpError> {
        let mut store = self.store()?;
        store.index_repo().map_err(internal)?;
        store.all_nodes().map_err(internal)
    }

    #[tool(description = "Scan the repo (or given paths) and return cross-boundary contract mismatches — MISSING_ENDPOINT, FIELD_REMOVED, TYPE_MISMATCH, SCHEMA_COLUMN_DRIFT, MISSING_ENV_KEY, ORPHAN_ENV_VAR — with exact file:line pointers for both sides.")]
    async fn verify_seams(&self, Parameters(p): Parameters<VerifySeamsParams>) -> Result<CallToolResult, McpError> {
        let nodes = self.nodes()?;
        let mm = diff::verify(&nodes);
        let mm = diff::path_filter(mm, &p.paths.clone().unwrap_or_default());
        let mm = diff::severity_filter(mm, p.severity.as_deref());
        let count = mm.len();
        Ok(json_result(&serde_json::json!({ "count": count, "mismatches": mm })))
    }

    #[tool(description = "Trace a seam: given an endpoint path (e.g. /api/orders), JSON field, SQL table/column, or env var, return every producer and consumer across all languages so you see the full blast radius before editing.")]
    async fn trace_seam(&self, Parameters(p): Parameters<TraceSeamParams>) -> Result<CallToolResult, McpError> {
        let nodes = self.nodes()?;
        Ok(json_result(&diff::trace(&nodes, &p.query, p.file.as_deref())))
    }

    #[tool(description = "Find dead contracts: backend routes with zero frontend callers, frontend fetch calls targeting non-existent routes, and defined .env keys never read in code.")]
    async fn find_dead_contracts(&self, Parameters(p): Parameters<DeadContractsParams>) -> Result<CallToolResult, McpError> {
        let nodes = self.nodes()?;
        let mut dead = diff::dead_contracts(&nodes);
        if let Some(scope) = &p.scope {
            let s = scope.trim_start_matches('/');
            dead.retain(|d| d.node.file.starts_with(s));
        }
        Ok(json_result(&serde_json::json!({ "count": dead.len(), "dead_contracts": dead })))
    }

    #[tool(description = "Return a compact, token-efficient map of all detected cross-language boundaries in the repository (api_frontend, schema_sql, env_config) with counts and examples.")]
    async fn seam_map(&self, Parameters(_p): Parameters<SeamMapParams>) -> Result<CallToolResult, McpError> {
        let nodes = self.nodes()?;
        Ok(json_result(&diff::seam_map(&nodes)))
    }
}

#[tool_handler]
impl ServerHandler for SeamServer {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info = Implementation::new("seam-mcp", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(
            "Detects cross-boundary wire-contract drift (API↔frontend, schema↔SQL, env↔code). \
             Use trace_seam before renaming routes/fields/columns/env vars; verify_seams is the final gate."
                .to_string(),
        );
        info
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Serve => {
            let root = std::env::current_dir()?;
            let server = SeamServer::new(root).serve(rmcp::transport::stdio()).await?;
            server.waiting().await?;
        }
        Cmd::HookPostEdit => {
            hook::run_hook_post_edit()?;
        }
        Cmd::Verify(args) => {
            verify::run_verify(args)?;
        }
    }
    Ok(())
}
