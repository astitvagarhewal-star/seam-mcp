//! `seam-mcp verify` — one-shot CLI check (handy for CI and tests).

use seam_core::db::Store;
use seam_core::diff;
use seam_core::index::canonical_root;
use seam_core::ir::{Mismatch, Severity};
use std::path::PathBuf;

#[derive(clap::Args)]
pub struct VerifyArgs {
    /// Repo root to scan
    #[arg(long, default_value = ".")]
    pub root: PathBuf,
    /// Restrict to these repo-relative paths
    #[arg(long)]
    pub paths: Option<Vec<String>>,
    /// Filter by severity: "error" or "warning"
    #[arg(long)]
    pub severity: Option<String>,
    /// Emit JSON instead of text
    #[arg(long)]
    pub json: bool,
    /// Exit with status 1 when a printed mismatch meets this severity threshold
    /// (`none` preserves the historical always-exit-0 behavior)
    #[arg(long, value_enum, default_value_t = FailOn::None)]
    pub fail_on: FailOn,
}

/// Severity threshold that turns printed mismatches into a non-zero exit code.
/// Applied after `--paths` / `--severity` filtering, so it reflects what is
/// actually reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum FailOn {
    None,
    Error,
    Warning,
}

impl FailOn {
    pub fn triggered(self, mismatches: &[Mismatch]) -> bool {
        match self {
            FailOn::None => false,
            FailOn::Error => mismatches.iter().any(|m| m.severity == Severity::Error),
            FailOn::Warning => !mismatches.is_empty(),
        }
    }
}

/// Accepted `--severity` / MCP `severity` values. Invalid values are rejected
/// instead of silently skipping the filter.
pub fn is_valid_severity(severity: &str) -> bool {
    matches!(severity.to_ascii_lowercase().as_str(), "error" | "warning")
}

/// Pull the values wrapped in backticks out of a mismatch message.
fn backticks(message: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = message;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else { break };
        out.push(&after[..end]);
        rest = &after[end + 1..];
    }
    out
}

/// Human-actionable explanation of one mismatch: expected vs actual wire
/// contract, a concrete fix suggestion, and a confidence level. Additive to the
/// serialized `Mismatch` fields so existing consumers keep working.
fn explain(m: &Mismatch) -> (String, String, String, &'static str) {
    use seam_core::ir::MismatchKind;
    let bt = backticks(&m.message);
    let field = bt.first().copied().unwrap_or("this contract");
    match m.kind {
        MismatchKind::MissingEndpoint => {
            let endpoint = m
                .consumer
                .as_ref()
                .map(|c| c.name.as_str())
                .unwrap_or(field);
            (
                format!("backend route matching `{endpoint}`"),
                "no matching backend route".to_string(),
                format!(
                    "Add the `{endpoint}` handler on the backend, or fix the URL/method at {}",
                    m.consumer
                        .as_ref()
                        .map(|c| format!("{}:{}", c.file, c.line))
                        .unwrap_or_else(|| "the frontend call site".to_string())
                ),
                "high",
            )
        }
        MismatchKind::FieldRemoved => {
            let missing_side = if m.producer.is_some() && m.consumer.is_none() {
                "consumer type"
            } else if m.consumer.is_some() && m.producer.is_none() {
                "backend struct/schema"
            } else {
                "matching field on the other side"
            };
            (
                format!("field `{field}` present on both sides"),
                format!("missing in {missing_side}"),
                format!(
                    "Add the field to {missing_side}, or remove the stale reference; if only the naming differs, add a serde `#[serde(rename = ...)]` / Prisma `@map(...)` mapping"
                ),
                "high",
            )
        }
        MismatchKind::TypeMismatch => {
            let (expected, actual) = if bt.len() >= 3 {
                (bt[1].to_string(), bt[2].to_string())
            } else if bt.len() == 2 {
                (bt[1].to_string(), "mismatched type".to_string())
            } else {
                (
                    "matching types on both sides".to_string(),
                    m.message.clone(),
                )
            };
            let suggestion = if m.message.contains("nullability") {
                "Align optionality: either accept `null`/optional on the consumer side or make the backend field non-nullable".to_string()
            } else {
                format!(
                    "Align the wire type for `{field}` on both sides (e.g. serialize as a string, or convert at the boundary)"
                )
            };
            let confidence = if m.severity == seam_core::ir::Severity::Error {
                "high"
            } else {
                "medium"
            };
            (expected, actual, suggestion, confidence)
        }
        MismatchKind::SchemaColumnDrift => {
            let column = bt.first().copied().unwrap_or("column");
            (
                format!("column `{column}` exists in the current schema"),
                format!("column `{column}` missing or incompatible in schema DDL"),
                format!(
                    "Add a migration defining `{column}`, or update the SQL reference at {}",
                    m.consumer
                        .as_ref()
                        .map(|c| format!("{}:{}", c.file, c.line))
                        .unwrap_or_else(|| "the SQL consumer".to_string())
                ),
                "high",
            )
        }
        MismatchKind::MissingEnvKey => {
            let key = bt.first().copied().unwrap_or(field);
            (
                format!("`{key}` defined in .env/.env.example/docker-compose"),
                format!("`{key}` is read in code but never defined"),
                format!(
                    "Define `{key}=` in `.env.example` / compose config (never commit real secrets), or remove the read at {}",
                    m.consumer
                        .as_ref()
                        .map(|c| format!("{}:{}", c.file, c.line))
                        .unwrap_or_else(|| "the code reference".to_string())
                ),
                "high",
            )
        }
        MismatchKind::OrphanEnvVar => {
            let key = bt.first().copied().unwrap_or(field);
            (
                format!("`{key}` read somewhere in application code"),
                format!("`{key}` is defined but never read"),
                format!(
                    "Read `{key}` in code, or remove it from the env/compose definition at {}",
                    m.producer
                        .as_ref()
                        .map(|p| format!("{}:{}", p.file, p.line))
                        .unwrap_or_else(|| "the definition".to_string())
                ),
                "medium",
            )
        }
    }
}

/// Enrich a mismatch with file:line locations, expected/actual contract,
/// suggested fix, and confidence — while keeping every original field.
pub fn mismatch_diagnostic(m: &Mismatch) -> serde_json::Value {
    let mut val = serde_json::to_value(m).unwrap_or_else(|_| serde_json::json!({}));
    let (expected, actual, suggested_fix, confidence) = explain(m);
    let mut locations = Vec::new();
    if let Some(p) = &m.producer {
        locations.push(format!("{}:{}", p.file, p.line));
    }
    if let Some(c) = &m.consumer {
        locations.push(format!("{}:{}", c.file, c.line));
    }
    if let serde_json::Value::Object(map) = &mut val {
        map.insert("locations".into(), serde_json::json!(locations));
        map.insert("expected".into(), serde_json::Value::String(expected));
        map.insert("actual".into(), serde_json::Value::String(actual));
        map.insert(
            "suggested_fix".into(),
            serde_json::Value::String(suggested_fix),
        );
        map.insert(
            "confidence".into(),
            serde_json::Value::String(confidence.into()),
        );
    }
    val
}

pub fn run_verify(args: VerifyArgs) -> anyhow::Result<i32> {
    let root = canonical_root(&args.root);
    if let Some(paths) = &args.paths {
        for p in paths {
            if p.split(['/', '\\']).any(|seg| seg == "..") {
                anyhow::bail!("path `{p}` must stay inside the workspace root");
            }
        }
    }
    if let Some(sev) = &args.severity {
        if !is_valid_severity(sev) {
            anyhow::bail!("invalid --severity `{sev}` (expected `error` or `warning`)");
        }
    }
    let mut store = Store::open(&root)?;
    let changed = store.index_repo()?;
    let nodes = store.all_nodes()?;
    let mm = diff::verify(&nodes);
    let mm = diff::path_filter(mm, &args.paths.clone().unwrap_or_default());
    let mm = diff::severity_filter(mm, args.severity.as_deref());

    if args.json {
        let diagnostics: Vec<serde_json::Value> = mm.iter().map(mismatch_diagnostic).collect();
        println!("{}", serde_json::to_string_pretty(&diagnostics)?);
    } else if mm.is_empty() {
        println!(
            "seam-mcp: all seams intact ({} nodes indexed, {changed} files changed)",
            nodes.len()
        );
    } else {
        println!("seam-mcp: {} mismatch(es)", mm.len());
        for m in &mm {
            println!(
                "[{}] {} {}",
                m.kind.as_str(),
                m.severity.as_str(),
                m.message
            );
            if let Some(p) = &m.producer {
                println!("  producer: {}:{} ({})", p.file, p.line, p.name);
            }
            if let Some(c) = &m.consumer {
                println!("  consumer: {}:{} ({})", c.file, c.line, c.name);
            }
            let (expected, actual, fix, confidence) = explain(m);
            println!("  expected: {expected}");
            println!("  actual: {actual}");
            println!("  fix: {fix} (confidence: {confidence})");
        }
    }
    Ok(if args.fail_on.triggered(&mm) { 1 } else { 0 })
}
