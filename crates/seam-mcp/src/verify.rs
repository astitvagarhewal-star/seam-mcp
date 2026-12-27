//! `seam-mcp verify` — one-shot CLI check (handy for CI and tests).

use seam_core::db::Store;
use seam_core::diff;
use seam_core::index::canonical_root;
use seam_core::ir::{Mismatch, NodeRef, Severity};
use std::path::{Path, PathBuf};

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
    /// Output format: `text` (default), `json`, or `sarif` (SARIF v2.1.0).
    /// `--json` is kept as a shorthand for `--format json`.
    #[arg(long, value_enum)]
    pub format: Option<OutputFormat>,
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

/// Output format for `verify`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum OutputFormat {
    /// Human-readable text (default).
    Text,
    /// JSON array of diagnostics (same as `--json`).
    Json,
    /// SARIF v2.1.0 JSON for code-scanning and CI integrations.
    Sarif,
}

impl VerifyArgs {
    /// Resolve the effective output format. An explicit `--format` wins;
    /// otherwise the legacy `--json` flag implies JSON; else human text.
    pub fn output_format(&self) -> OutputFormat {
        match self.format {
            Some(f) => f,
            None if self.json => OutputFormat::Json,
            None => OutputFormat::Text,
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

const SARIF_SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const SARIF_VERSION: &str = "2.1.0";

/// Map a seam severity to the SARIF `level` vocabulary.
fn sarif_level(sev: Severity) -> &'static str {
    match sev {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}

/// Render a node file path as a workspace-relative, forward-slash artifact URI.
/// Extracted paths are normally already relative; this defensively strips an
/// absolute workspace root and normalizes Windows separators so URIs stay
/// inside the workspace and use `/` as SARIF requires.
fn artifact_uri(file: &str, root: &Path) -> String {
    let p = Path::new(file);
    let rel = if p.is_absolute() {
        p.strip_prefix(root).unwrap_or(p)
    } else {
        p
    };
    rel.to_string_lossy().replace('\\', "/")
}

/// A SARIF physical location (artifact URI + start line) for one contract node.
fn physical_location(node: &NodeRef, root: &Path) -> serde_json::Value {
    serde_json::json!({
        "artifactLocation": { "uri": artifact_uri(&node.file, root) },
        "region": { "startLine": node.line }
    })
}

/// Convert one mismatch into a SARIF result. The consumer/usage site is the
/// primary location; when both sides exist, the opposite side (typically the
/// producer) is reported in `relatedLocations`.
fn sarif_result(m: &Mismatch, root: &Path) -> serde_json::Value {
    let mut result = serde_json::json!({
        "ruleId": m.kind.as_str(),
        "level": sarif_level(m.severity),
        "message": { "text": m.message.clone() },
    });

    let (primary, other): (Option<&NodeRef>, Option<&NodeRef>) = match (&m.consumer, &m.producer) {
        (Some(c), Some(p)) => (Some(c), Some(p)),
        (Some(c), None) => (Some(c), None),
        (None, Some(p)) => (Some(p), None),
        (None, None) => (None, None),
    };

    if let Some(node) = primary {
        result["locations"] = serde_json::json!([{
            "physicalLocation": physical_location(node, root)
        }]);
    }
    if let Some(node) = other {
        result["relatedLocations"] = serde_json::json!([{
            "message": { "text": "producer" },
            "physicalLocation": physical_location(node, root)
        }]);
    }
    result
}

/// Build a SARIF v2.1.0 document for the reported mismatches. `results` is
/// always present (possibly empty), so clean repos emit valid SARIF.
fn build_sarif(mm: &[Mismatch], root: &Path) -> serde_json::Value {
    // One rule descriptor per kind present. The rule level is the worst
    // severity seen for that kind; each result still carries its own `level`.
    let mut rule_error: std::collections::BTreeMap<String, bool> =
        std::collections::BTreeMap::new();
    for m in mm {
        let id = m.kind.as_str().to_string();
        let has_error = rule_error.entry(id).or_insert(false);
        if m.severity == Severity::Error {
            *has_error = true;
        }
    }
    let rules: Vec<serde_json::Value> = rule_error
        .iter()
        .map(|(id, &has_error)| {
            let level = if has_error { "error" } else { "warning" };
            serde_json::json!({
                "id": id.clone(),
                "name": id.clone(),
                "shortDescription": { "text": id.clone() },
                "defaultConfiguration": { "level": level }
            })
        })
        .collect();

    let results: Vec<serde_json::Value> = mm.iter().map(|m| sarif_result(m, root)).collect();

    serde_json::json!({
        "$schema": SARIF_SCHEMA,
        "version": SARIF_VERSION,
        "runs": [{
            "tool": {
                "driver": {
                    "name": "seam-mcp",
                    "version": env!("CARGO_PKG_VERSION"),
                    "informationUri": "https://github.com/astitvagarhewal-star/seam-mcp",
                    "rules": rules
                }
            },
            "results": results
        }]
    })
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

    match args.output_format() {
        OutputFormat::Sarif => {
            let sarif = build_sarif(&mm, &root);
            println!("{}", serde_json::to_string_pretty(&sarif)?);
        }
        OutputFormat::Json => {
            let diagnostics: Vec<serde_json::Value> = mm.iter().map(mismatch_diagnostic).collect();
            println!("{}", serde_json::to_string_pretty(&diagnostics)?);
        }
        OutputFormat::Text => {
            if mm.is_empty() {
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
        }
    }
    Ok(if args.fail_on.triggered(&mm) { 1 } else { 0 })
}
