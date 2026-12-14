//! Seam diff engine: match producers against consumers across boundaries and
//! emit structured mismatches with file:line on both sides. Also implements
//! trace_seam, find_dead_contracts, and seam_map.

use crate::ir::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Run all boundary checks. Deterministic order: errors first, then by kind/file.
pub fn verify(nodes: &[ContractNode]) -> Vec<Mismatch> {
    let mut out = Vec::new();
    check_routes(nodes, &mut out);
    check_fields(nodes, &mut out);
    check_columns(nodes, &mut out);
    check_env(nodes, &mut out);
    out.sort_by(|a, b| {
        b.severity.cmp(&a.severity).then_with(|| a.kind.as_str().cmp(b.kind.as_str())).then_with(|| {
            let af = a.consumer.as_ref().or(a.producer.as_ref()).map(|r| r.file.as_str()).unwrap_or("");
            let bf = b.consumer.as_ref().or(b.producer.as_ref()).map(|r| r.file.as_str()).unwrap_or("");
            af.cmp(bf)
        })
    });
    out
}

pub fn severity_filter(mismatches: Vec<Mismatch>, severity: Option<&str>) -> Vec<Mismatch> {
    match severity.map(|s| s.to_lowercase()) {
        Some(s) if s == "error" => mismatches.into_iter().filter(|m| m.severity == Severity::Error).collect(),
        Some(s) if s == "warning" => mismatches.into_iter().filter(|m| m.severity == Severity::Warning).collect(),
        _ => mismatches,
    }
}

pub fn path_filter(mismatches: Vec<Mismatch>, paths: &[String]) -> Vec<Mismatch> {
    if paths.is_empty() {
        return mismatches;
    }
    mismatches
        .into_iter()
        .filter(|m| {
            let touched = |r: &Option<NodeRef>| {
                r.as_ref().map(|r| paths.iter().any(|p| r.file.starts_with(p.trim_start_matches('/')))).unwrap_or(false)
            };
            touched(&m.producer) || touched(&m.consumer)
        })
        .collect()
}

fn check_routes(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let routes: Vec<&ContractNode> = nodes.iter().filter(|n| n.kind == NodeKind::Route).collect();
    for c in nodes.iter().filter(|n| n.kind == NodeKind::FetchCall) {
        let Some((m, p)) = c.name.split_once(' ') else { continue };
        let csegs = normalize_route_path(p);
        let matched = routes.iter().any(|r| {
            let Some((rm, rp)) = r.name.split_once(' ') else { return false };
            rm.eq_ignore_ascii_case(m) && route_path_matches(&normalize_route_path(rp), &csegs)
        });
        if !matched {
            out.push(Mismatch {
                kind: MismatchKind::MissingEndpoint,
                severity: Severity::Error,
                message: format!("{m} {p} targets no backend route"),
                producer: None,
                consumer: Some(c.node_ref()),
            });
        }
    }
}

fn check_fields(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let structs: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && !n.name.contains('.'))
        .collect();
    let producer_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && matches!(n.lang.as_str(), "rust" | "python" | "go") && n.name.contains('.'))
        .collect();
    let consumer_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && (n.lang == "ts" || n.lang == "js") && n.name.contains('.'))
        .collect();

    for cf in &consumer_fields {
        let Some((sname, field)) = cf.name.split_once('.') else { continue };
        let Some(ps) = structs.iter().find(|s| matches!(s.lang.as_str(), "rust" | "python" | "go") && s.name == sname) else { continue };
        let prod = producer_fields
            .iter()
            .find(|f| f.shape == sname && f.name.split_once('.').map(|(_, w)| w) == Some(field));
        match prod {
            None => out.push(Mismatch {
                kind: MismatchKind::FieldRemoved,
                severity: Severity::Error,
                message: format!("`{}` field `{field}` has no matching field in backend struct `{sname}`", cf.name),
                producer: Some(ps.node_ref()),
                consumer: Some(cf.node_ref()),
            }),
            Some(p) => {
                if let (Some(a), Some(b)) = (json_type(&p.lang, &p.detail), json_type(&cf.lang, &cf.detail)) {
                    if a != b {
                        out.push(Mismatch {
                            kind: MismatchKind::TypeMismatch,
                            severity: Severity::Warning,
                            message: format!(
                                "`{}` type drift: backend `{}` vs frontend `{}`",
                                cf.name, p.detail, cf.detail
                            ),
                            producer: Some(p.node_ref()),
                            consumer: Some(cf.node_ref()),
                        });
                    }
                }
            }
        }
    }
}

fn check_columns(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let mut tables: HashSet<String> = HashSet::new();
    let mut present: HashMap<String, HashSet<String>> = HashMap::new();
    let mut dropped: HashMap<(String, String), &ContractNode> = HashMap::new();
    let mut table_node: HashMap<String, &ContractNode> = HashMap::new();
    for n in nodes.iter().filter(|n| n.kind == NodeKind::Column) {
        let Some((t, c)) = n.name.split_once('.') else { continue };
        match n.shape.as_str() {
            "present" => {
                tables.insert(t.to_string());
                present.entry(t.to_string()).or_default().insert(c.to_string());
                table_node.entry(t.to_string()).or_insert(n);
            }
            "dropped" => {
                dropped.insert((t.to_string(), c.to_string()), n);
            }
            _ => {}
        }
    }
    for r in nodes.iter().filter(|n| n.kind == NodeKind::SqlRef) {
        let Some((t, c)) = r.name.split_once('.') else { continue };
        if !tables.contains(t) {
            continue; // unknown table: nothing to check against
        }
        // effective columns = created/added minus dropped
        let mut cols = present.get(t).cloned().unwrap_or_default();
        let dropped_cols: HashSet<String> = dropped.keys().filter(|(dt, _)| dt == t).map(|(_, dc)| dc.clone()).collect();
        for dc in dropped_cols {
            cols.remove(&dc);
        }
        if !cols.contains(c) {
            let producer = dropped
                .get(&(t.to_string(), c.to_string()))
                .copied()
                .or_else(|| table_node.get(t).copied())
                .map(|n| n.node_ref());
            out.push(Mismatch {
                kind: MismatchKind::SchemaColumnDrift,
                severity: Severity::Error,
                message: format!("SQL references `{}.{c}` but that column is not in the schema", t),
                producer,
                consumer: Some(r.node_ref()),
            });
        }
    }
}

fn check_env(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let keys: HashSet<&str> = nodes.iter().filter(|n| n.kind == NodeKind::EnvKey).map(|n| n.name.as_str()).collect();
    let reads: HashSet<&str> = nodes.iter().filter(|n| n.kind == NodeKind::EnvRead).map(|n| n.name.as_str()).collect();
    for r in nodes.iter().filter(|n| n.kind == NodeKind::EnvRead) {
        if !keys.contains(r.name.as_str()) {
            out.push(Mismatch {
                kind: MismatchKind::MissingEnvKey,
                severity: Severity::Error,
                message: format!("code reads env var `{}` but it is not defined in .env/.env.example/docker-compose", r.name),
                producer: None,
                consumer: Some(r.node_ref()),
            });
        }
    }
    for k in nodes.iter().filter(|n| n.kind == NodeKind::EnvKey) {
        if !reads.contains(k.name.as_str()) {
            out.push(Mismatch {
                kind: MismatchKind::OrphanEnvVar,
                severity: Severity::Warning,
                message: format!("env key `{}` is defined but never read in code", k.name),
                producer: Some(k.node_ref()),
                consumer: None,
            });
        }
    }
}

fn rust_json_type(ty: &str) -> Option<&'static str> {
    let mut t = ty.trim().trim_start_matches('&').trim();
    while let Some(inner) = t.strip_prefix("Option<").and_then(|x| x.strip_suffix('>')) {
        t = inner.trim();
    }
    if t.starts_with("Vec<") || t.starts_with('[') || t.starts_with("HashSet<") || t.starts_with("BTreeSet<") {
        return Some("array");
    }
    if t.starts_with("HashMap<") || t.starts_with("BTreeMap<") {
        return Some("object");
    }
    Some(match t {
        "String" | "str" | "CString" | "CStr" | "Box<str>" => "string",
        "bool" => "boolean",
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize"
        | "f32" | "f64" => "number",
        _ => return None,
    })
}

fn ts_json_type(ty: &str) -> Option<&'static str> {
    let base = ty
        .split('|')
        .map(|p| p.trim())
        .find(|p| !p.is_empty() && *p != "null" && *p != "undefined")?;
    if base.ends_with("[]") || base.starts_with("Array<") {
        return Some("array");
    }
    Some(match base {
        "string" => "string",
        "number" | "bigint" => "number",
        "boolean" => "boolean",
        "object" => "object",
        _ => return None,
    })
}

/// Map a producer/consumer field type to a JSON type per language.
fn json_type(lang: &str, ty: &str) -> Option<&'static str> {
    match lang {
        "rust" => rust_json_type(ty),
        "python" => py_json_type(ty),
        "go" => go_json_type(ty),
        _ => ts_json_type(ty),
    }
}

fn py_json_type(ty: &str) -> Option<&'static str> {
    let t = ty.trim();
    const LISTY: [&str; 8] = ["list", "List", "tuple", "Tuple", "set", "Set", "Sequence", "Iterable"];
    const DICTY: [&str; 3] = ["dict", "Dict", "Mapping"];
    if LISTY.iter().any(|p| t.starts_with(p)) || t.ends_with("[]") {
        return Some("array");
    }
    if DICTY.iter().any(|p| t.starts_with(p)) {
        return Some("object");
    }
    Some(match t.split('[').next().unwrap_or(t).trim() {
        "str" => "string",
        "bool" => "boolean",
        "int" | "float" | "Decimal" | "complex" => "number",
        _ => return None,
    })
}

fn go_json_type(ty: &str) -> Option<&'static str> {
    let t = ty.trim().trim_start_matches('*');
    if t.starts_with("[]") {
        return Some("array");
    }
    if t.starts_with("map[") {
        return Some("object");
    }
    Some(match t {
        "string" => "string",
        "bool" => "boolean",
        "int" | "int8" | "int16" | "int32" | "int64" | "uint" | "uint8" | "uint16" | "uint32" | "uint64"
        | "uintptr" | "float32" | "float64" | "byte" | "rune" | "any" => "number",
        _ => return None,
    })
}

// ---------- trace_seam ----------

#[derive(Clone, Debug, Serialize)]
pub struct TraceResult {
    pub query: String,
    pub producers: Vec<ContractNode>,
    pub consumers: Vec<ContractNode>,
}

pub fn trace(nodes: &[ContractNode], query: &str, file: Option<&str>) -> TraceResult {
    let q = query.to_lowercase();
    let matches = nodes.iter().filter(|n| {
        if let Some(f) = file {
            if n.file != f {
                return false;
            }
        }
        let hay = format!("{} {} {}", n.name, n.shape, n.detail).to_lowercase();
        hay.contains(&q)
    });
    let mut producers = Vec::new();
    let mut consumers = Vec::new();
    for n in matches {
        if n.kind.is_producer() || (n.kind == NodeKind::JsonField && n.lang == "rust") {
            producers.push(n.clone());
        } else {
            consumers.push(n.clone());
        }
    }
    TraceResult { query: query.to_string(), producers, consumers }
}

// ---------- find_dead_contracts ----------

#[derive(Clone, Debug, Serialize)]
pub struct DeadContract {
    pub kind: String,
    pub node: ContractNode,
    pub note: String,
}

pub fn dead_contracts(nodes: &[ContractNode]) -> Vec<DeadContract> {
    let mut out = Vec::new();
    let routes: Vec<&ContractNode> = nodes.iter().filter(|n| n.kind == NodeKind::Route).collect();
    let fetches: Vec<&ContractNode> = nodes.iter().filter(|n| n.kind == NodeKind::FetchCall).collect();

    for r in &routes {
        let Some((rm, rp)) = r.name.split_once(' ') else { continue };
        let rsegs = normalize_route_path(rp);
        let used = fetches.iter().any(|f| {
            let Some((fm, fp)) = f.name.split_once(' ') else { return false };
            fm.eq_ignore_ascii_case(rm) && route_path_matches(&rsegs, &normalize_route_path(fp))
        });
        if !used {
            out.push(DeadContract {
                kind: "unused_route".to_string(),
                node: (*r).clone(),
                note: "backend route has zero frontend callers".to_string(),
            });
        }
    }
    for f in &fetches {
        let Some((fm, fp)) = f.name.split_once(' ') else { continue };
        let fsegs = normalize_route_path(fp);
        let exists = routes.iter().any(|r| {
            let Some((rm, rp)) = r.name.split_once(' ') else { return false };
            rm.eq_ignore_ascii_case(fm) && route_path_matches(&normalize_route_path(rp), &fsegs)
        });
        if !exists {
            out.push(DeadContract {
                kind: "fetch_without_route".to_string(),
                node: (*f).clone(),
                note: "frontend call targets a non-existent route".to_string(),
            });
        }
    }
    let reads: HashSet<&str> = nodes.iter().filter(|n| n.kind == NodeKind::EnvRead).map(|n| n.name.as_str()).collect();
    for k in nodes.iter().filter(|n| n.kind == NodeKind::EnvKey) {
        if !reads.contains(k.name.as_str()) {
            out.push(DeadContract {
                kind: "unused_env_key".to_string(),
                node: k.clone(),
                note: "defined env key is never read in code".to_string(),
            });
        }
    }
    out
}

// ---------- seam_map ----------

#[derive(Clone, Debug, Serialize)]
pub struct BoundarySummary {
    pub boundary: &'static str,
    pub producers: usize,
    pub consumers: usize,
    pub examples: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SeamMap {
    pub boundaries: Vec<BoundarySummary>,
    pub totals: HashMap<String, usize>,
}

pub fn seam_map(nodes: &[ContractNode]) -> SeamMap {
    let count = |k: NodeKind| nodes.iter().filter(|n| n.kind == k).count();
    let examples = |k: NodeKind| {
        nodes.iter().filter(|n| n.kind == k).take(5).map(|n| format!("{} ({}:{})", n.name, n.file, n.line)).collect()
    };
    let boundaries = vec![
        BoundarySummary {
            boundary: "api_frontend",
            producers: count(NodeKind::Route),
            consumers: count(NodeKind::FetchCall),
            examples: examples(NodeKind::Route),
        },
        BoundarySummary {
            boundary: "schema_sql",
            producers: count(NodeKind::Column),
            consumers: count(NodeKind::SqlRef),
            examples: examples(NodeKind::Column),
        },
        BoundarySummary {
            boundary: "env_config",
            producers: count(NodeKind::EnvKey),
            consumers: count(NodeKind::EnvRead),
            examples: examples(NodeKind::EnvKey),
        },
    ];
    let mut totals = HashMap::new();
    for k in [
        NodeKind::Route,
        NodeKind::FetchCall,
        NodeKind::JsonField,
        NodeKind::Column,
        NodeKind::SqlRef,
        NodeKind::EnvKey,
        NodeKind::EnvRead,
    ] {
        totals.insert(k.as_str().to_string(), count(k));
    }
    SeamMap { boundaries, totals }
}
