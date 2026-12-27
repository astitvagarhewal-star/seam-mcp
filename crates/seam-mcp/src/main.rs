//! seam-mcp binary: `serve` (MCP stdio server), `hook-post-edit` (PostToolUse
//! hook), `verify` (one-shot CLI check for CI).
//!
//! Stdout hygiene: MCP speaks JSON-RPC on stdout, so ALL logging goes strictly
//! to stderr via tracing-subscriber — stdout carries only protocol frames.

use clap::{Parser, Subcommand};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{model::*, tool, tool_handler, tool_router};
use rmcp::{ErrorData as McpError, ServerHandler, ServiceExt};
use schemars::JsonSchema;
use seam_core::db::Store;
use seam_core::diff;
use seam_core::error::SeamError;
use seam_core::ir::{sanitize_text, ContractNode, Mismatch};
use seam_mcp::{hook, verify};
use serde::Deserialize;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use tokio::sync::Semaphore;

#[derive(Parser)]
#[command(
    name = "seam-mcp",
    version,
    about = "Cross-boundary wire-contract drift detector (MCP server + hook)"
)]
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

/// Map a seam-core error into a structured MCP error: human message plus a
/// machine-readable `seam_error` kind in the error data payload.
fn to_mcp(e: SeamError) -> McpError {
    let kind = e.kind().to_string();
    match &e {
        // Don't echo attempted paths back over MCP; log the detail locally on
        // stderr and return a generic message to the client.
        SeamError::PathEscape { .. } => {
            tracing::warn!(error = %e, "rejected path outside the workspace root");
            McpError::internal_error(
                "path is outside the workspace root",
                Some(serde_json::json!({ "seam_error": kind })),
            )
        }
        _ => McpError::internal_error(
            format!("{e}"),
            Some(serde_json::json!({ "seam_error": kind })),
        ),
    }
}

/// Reject path filters that try to escape the workspace root (`..` segments,
/// either separator).
fn validate_rel_filter(p: &str) -> Result<(), McpError> {
    if p.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(to_mcp(SeamError::InvalidInput(format!(
            "path `{p}` must stay inside the workspace root"
        ))));
    }
    Ok(())
}

/// Bounded pool of blocking slots for tree-sitter parsing + rusqlite work,
/// sized to available parallelism, so Tokio worker threads and stdio
/// JSON-RPC framing never run blocking code.
fn blocking_sem() -> Arc<Semaphore> {
    static SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| {
        let n = std::thread::available_parallelism()
            .map(NonZeroUsize::get)
            .unwrap_or(4);
        Arc::new(Semaphore::new(n))
    })
    .clone()
}

/// Run blocking indexing/diff work off the async runtime, inside
/// `spawn_blocking` and bounded by the semaphore.
async fn run_blocking<T, F>(f: F) -> Result<T, McpError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, SeamError> + Send + 'static,
{
    let permit = blocking_sem()
        .acquire_owned()
        .await
        .map_err(|e| McpError::internal_error(format!("blocking semaphore closed: {e}"), None))?;
    let res = tokio::task::spawn_blocking(f).await;
    drop(permit);
    match res {
        Ok(inner) => inner.map_err(to_mcp),
        Err(e) => Err(McpError::internal_error(
            format!("blocking task join error: {e}"),
            None,
        )),
    }
}

/// Recursively sanitize a JSON payload before it goes on the wire: strip ASCII
/// control characters (except `\n`/`\t`) from strings and bound their length,
/// so untrusted repo files cannot inject control sequences or huge snippets
/// into tool responses.
fn sanitize_payload(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::String(s) => serde_json::Value::String(sanitize_text(&s, 4096)),
        serde_json::Value::Array(a) => {
            serde_json::Value::Array(a.into_iter().map(sanitize_payload).collect())
        }
        serde_json::Value::Object(m) => serde_json::Value::Object(
            m.into_iter()
                .map(|(k, v)| (k, sanitize_payload(v)))
                .collect(),
        ),
        other => other,
    }
}

fn json_result<T: serde::Serialize>(v: &T) -> CallToolResult {
    let val = serde_json::to_value(v).unwrap_or(serde_json::Value::Null);
    let clean = sanitize_payload(val);
    CallToolResult::success(vec![ContentBlock::text(
        serde_json::to_string_pretty(&clean).unwrap_or_else(|_| "{}".to_string()),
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

    /// Index the repo (all blocking work inside spawn_blocking) and load nodes.
    async fn nodes(&self) -> Result<Vec<ContractNode>, McpError> {
        let root = self.root.clone();
        run_blocking(move || {
            let mut store = Store::open(&root)?;
            store.index_repo()?;
            store.all_nodes()
        })
        .await
    }

    #[tool(
        description = "Scan the repo (or given paths) and return cross-boundary contract mismatches — MISSING_ENDPOINT, FIELD_REMOVED, TYPE_MISMATCH, SCHEMA_COLUMN_DRIFT, MISSING_ENV_KEY, ORPHAN_ENV_VAR — with exact file:line pointers for both sides."
    )]
    async fn verify_seams(
        &self,
        Parameters(p): Parameters<VerifySeamsParams>,
    ) -> Result<CallToolResult, McpError> {
        let paths = p.paths.clone().unwrap_or_default();
        for pth in &paths {
            validate_rel_filter(pth)?;
        }
        let severity = p.severity.clone();
        if let Some(sev) = &severity {
            if !verify::is_valid_severity(sev) {
                return Err(to_mcp(SeamError::InvalidInput(format!(
                    "invalid severity `{sev}` (expected `error` or `warning`)"
                ))));
            }
        }
        let root = self.root.clone();
        let mm: Vec<Mismatch> = run_blocking(move || {
            let mut store = Store::open(&root)?;
            store.index_repo()?;
            let nodes = store.all_nodes()?;
            Ok(diff::verify(&nodes))
        })
        .await?;
        let mm = diff::path_filter(mm, &paths);
        let mm = diff::severity_filter(mm, severity.as_deref());
        let count = mm.len();
        // Enrich each mismatch with expected/actual, file:line locations, a
        // suggested fix, and confidence while preserving the base fields.
        let diagnostics: Vec<serde_json::Value> =
            mm.iter().map(verify::mismatch_diagnostic).collect();
        Ok(json_result(
            &serde_json::json!({ "count": count, "mismatches": diagnostics }),
        ))
    }

    #[tool(
        description = "Trace a seam: given an endpoint path (e.g. /api/orders), JSON field, SQL table/column, or env var, return every producer and consumer across all languages so you see the full blast radius before editing."
    )]
    async fn trace_seam(
        &self,
        Parameters(p): Parameters<TraceSeamParams>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(f) = &p.file {
            validate_rel_filter(f)?;
        }
        let nodes = self.nodes().await?;
        Ok(json_result(&diff::trace(
            &nodes,
            &p.query,
            p.file.as_deref(),
        )))
    }

    #[tool(
        description = "Find dead contracts: backend routes with zero frontend callers, frontend fetch calls targeting non-existent routes, and defined .env keys never read in code."
    )]
    async fn find_dead_contracts(
        &self,
        Parameters(p): Parameters<DeadContractsParams>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(scope) = &p.scope {
            validate_rel_filter(scope)?;
        }
        let nodes = self.nodes().await?;
        let mut dead = diff::dead_contracts(&nodes);
        if let Some(scope) = &p.scope {
            let s = scope.trim_start_matches('/');
            dead.retain(|d| d.node.file.starts_with(s));
        }
        Ok(json_result(
            &serde_json::json!({ "count": dead.len(), "dead_contracts": dead }),
        ))
    }

    #[tool(
        description = "Return a compact, token-efficient map of all detected cross-language boundaries in the repository (api_frontend, schema_sql, env_config) with counts and examples."
    )]
    async fn seam_map(
        &self,
        Parameters(_p): Parameters<SeamMapParams>,
    ) -> Result<CallToolResult, McpError> {
        let nodes = self.nodes().await?;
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
async fn main() -> anyhow::Result<std::process::ExitCode> {
    // Stdout is the MCP JSON-RPC channel: logs go strictly to stderr.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .init();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Serve => {
            let root = std::env::current_dir()?;
            let root = seam_core::index::canonical_root(&root);
            tracing::debug!(root = %root.display(), "seam-mcp serve starting");
            let server = SeamServer::new(root)
                .serve(rmcp::transport::stdio())
                .await?;
            server.waiting().await?;
        }
        Cmd::HookPostEdit => {
            hook::run_hook_post_edit()?;
        }
        Cmd::Verify(args) => {
            let code = verify::run_verify(args)?;
            return Ok(std::process::ExitCode::from(code as u8));
        }
    }
    Ok(std::process::ExitCode::SUCCESS)
}
