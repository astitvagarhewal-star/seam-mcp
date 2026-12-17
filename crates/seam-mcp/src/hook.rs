//! `seam-mcp hook-post-edit` — Claude Code PostToolUse hook.
//!
//! Reads the hook JSON payload from stdin, incrementally re-indexes only the
//! edited file(s) in SQLite (mtime/hash fast path lives in `Store::index_file`),
//! checks the seams connected to them, and returns a <10-line warning only when
//! a cross-boundary contract broke. Clean → empty output, exit 0.
//! Errors → stderr only, exit 0 (never break the agent loop).
//!
//! This subcommand is a one-shot process (the hook fires per tool call), so the
//! work stays synchronous — the tokio `spawn_blocking` + semaphore isolation is
//! applied in the long-lived `serve` MCP server instead. Every `file_path` in
//! the payload is canonicalized and sandboxed to the workspace root: anything
//! resolving outside the root is skipped with a warning, never read.

use seam_core::db::Store;
use seam_core::diff;
use seam_core::index::{canonical_root, is_ignored_path, lang_for, rel_path, resolve_in_root};
use std::path::{Path, PathBuf};

pub fn run_hook_post_edit() -> anyhow::Result<()> {
    // Stdout belongs to the hook protocol (empty = clean); logs go to stderr.
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .try_init();
    let mut buf = String::new();
    // Hook payloads are tiny JSON objects; cap stdin so a malformed stream
    // cannot make the per-edit hook allocate unbounded memory.
    const MAX_HOOK_PAYLOAD_BYTES: u64 = 1024 * 1024;
    if let Err(e) = std::io::Read::read_to_string(
        &mut std::io::Read::take(std::io::stdin(), MAX_HOOK_PAYLOAD_BYTES),
        &mut buf,
    ) {
        // Invalid UTF-8 or other read errors must not break the agent loop
        tracing::warn!(error = %e, "hook stdin read failed");
        return Ok(());
    }
    match handle_payload(&buf) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
        }
        Err(e) => eprintln!("seam-mcp hook error: {e:#}"),
    }
    Ok(())
}

/// Process one hook payload; returns the warning text (empty when clean).
pub fn handle_payload(buf: &str) -> anyhow::Result<String> {
    if buf.trim().is_empty() {
        return Ok(String::new());
    }
    let v: serde_json::Value = serde_json::from_str(buf)?;

    let root = v
        .get("cwd")
        .and_then(|c| c.as_str())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let root = canonical_root(&root);

    let mut store = Store::open(&root)?;
    let mut rels: Vec<String> = Vec::new();
    let collect = |fp: &str, store: &mut Store, rels: &mut Vec<String>| {
        // Sandbox: canonicalize the incoming path and reject anything that
        // resolves outside the workspace root before touching the filesystem.
        let rel = match resolve_in_root(&root, fp) {
            Ok(abs) => rel_path(&root, &abs),
            Err(e) => {
                tracing::warn!(file = fp, error = %e, "hook payload path rejected (outside workspace root)");
                return;
            }
        };
        if is_ignored_path(&rel) {
            return;
        }
        if lang_for(Path::new(&rel)).is_some() {
            if let Err(e) = store.index_file(&rel) {
                tracing::warn!(file = %rel, error = %e, "hook re-index failed");
            }
            rels.push(rel);
        }
    };
    if let Some(fp) = v.pointer("/tool_input/file_path").and_then(|x| x.as_str()) {
        collect(fp, &mut store, &mut rels);
    }
    if let Some(edits) = v.pointer("/tool_input/edits").and_then(|x| x.as_array()) {
        for e in edits {
            if let Some(fp) = e.get("file_path").and_then(|x| x.as_str()) {
                collect(fp, &mut store, &mut rels);
            }
        }
    }
    if rels.is_empty() {
        return Ok(String::new());
    }

    let nodes = store.all_nodes()?;
    let mismatches: Vec<_> = diff::verify(&nodes)
        .into_iter()
        // hook warns only on *broken* contracts (errors); dead-contract warnings
        // belong to verify_seams / find_dead_contracts, not the edit loop
        .filter(|m| m.severity == seam_core::ir::Severity::Error)
        .filter(|m| {
            rels.iter().any(|r| {
                m.producer.as_ref().map(|p| p.file.as_str()) == Some(r.as_str())
                    || m.consumer.as_ref().map(|c| c.file.as_str()) == Some(r.as_str())
            })
        })
        .collect();
    if mismatches.is_empty() {
        return Ok(String::new()); // clean: zero stdout, zero context tokens
    }

    let mut lines: Vec<String> = Vec::new();
    lines.push(format!(
        "⚠ seam-mcp: {} cross-boundary contract(s) broken by this edit",
        mismatches.len()
    ));
    for m in mismatches.iter().take(3) {
        lines.push(format!("  [{}] {}", m.kind.as_str(), m.message));
        if let Some(p) = &m.producer {
            lines.push(format!("    producer: {}:{}", p.file, p.line));
        }
        if let Some(c) = &m.consumer {
            lines.push(format!("    consumer: {}:{}", c.file, c.line));
        }
    }
    if mismatches.len() > 3 {
        lines.push(format!(
            "  … +{} more (run verify_seams)",
            mismatches.len() - 3
        ));
    }
    Ok(lines.into_iter().take(10).collect::<Vec<_>>().join("\n"))
}
