//! Normalized contract IR shared by all extractors and the diff engine.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NodeKind {
    /// Backend HTTP route producer, e.g. name = "GET /api/orders/*"
    Route,
    /// JSON field of a wire struct/interface, name = "Struct.field"
    JsonField,
    /// DB column producer (SQL DDL), name = "table.column", shape = "present"|"dropped"
    Column,
    /// Env/config key producer (.env, docker-compose), name = "KEY"
    EnvKey,
    /// Frontend HTTP call consumer, name = "GET /api/orders/*"
    FetchCall,
    /// Raw SQL reference consumer, name = "table.column"
    SqlRef,
    /// Env var read consumer, name = "KEY"
    EnvRead,
}

impl NodeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            NodeKind::Route => "route",
            NodeKind::JsonField => "json_field",
            NodeKind::Column => "column",
            NodeKind::EnvKey => "env_key",
            NodeKind::FetchCall => "fetch_call",
            NodeKind::SqlRef => "sql_ref",
            NodeKind::EnvRead => "env_read",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "route" => NodeKind::Route,
            "json_field" => NodeKind::JsonField,
            "column" => NodeKind::Column,
            "env_key" => NodeKind::EnvKey,
            "fetch_call" => NodeKind::FetchCall,
            "sql_ref" => NodeKind::SqlRef,
            "env_read" => NodeKind::EnvRead,
            _ => return None,
        })
    }

    pub fn is_producer(&self) -> bool {
        matches!(self, NodeKind::Route | NodeKind::Column | NodeKind::EnvKey)
    }
}

/// One extracted contract node (producer or consumer) anchored to a file:line.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContractNode {
    pub id: String,
    pub kind: NodeKind,
    pub lang: String,
    pub file: String,
    pub line: u32,
    pub name: String,
    pub shape: String,
    pub detail: String,
}

impl ContractNode {
    pub fn new(kind: NodeKind, lang: &str, file: &str, line: u32, name: String, shape: String, detail: String) -> Self {
        let id = format!("{}:{}:{}:{}", kind.as_str(), file, line, name);
        ContractNode { id, kind, lang: lang.to_string(), file: file.to_string(), line, name, shape, detail }
    }

    pub fn node_ref(&self) -> NodeRef {
        NodeRef { file: self.file.clone(), line: self.line, name: self.name.clone() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MismatchKind {
    MissingEndpoint,
    FieldRemoved,
    TypeMismatch,
    SchemaColumnDrift,
    MissingEnvKey,
    OrphanEnvVar,
}

impl MismatchKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            MismatchKind::MissingEndpoint => "MISSING_ENDPOINT",
            MismatchKind::FieldRemoved => "FIELD_REMOVED",
            MismatchKind::TypeMismatch => "TYPE_MISMATCH",
            MismatchKind::SchemaColumnDrift => "SCHEMA_COLUMN_DRIFT",
            MismatchKind::MissingEnvKey => "MISSING_ENV_KEY",
            MismatchKind::OrphanEnvVar => "ORPHAN_ENV_VAR",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Error,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeRef {
    pub file: String,
    pub line: u32,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mismatch {
    pub kind: MismatchKind,
    pub severity: Severity,
    pub message: String,
    pub producer: Option<NodeRef>,
    pub consumer: Option<NodeRef>,
}

/// Normalize a route path into segments; dynamic segments (`{id}`, `${id}`, `:id`, `<id>`) become `*`.
pub fn normalize_route_path(path: &str) -> Vec<String> {
    path.split('/')
        .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'' || c == '`'))
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with('{') || s.starts_with('$') || s.starts_with(':') || s.starts_with('<') || s == "*" {
                "*".to_string()
            } else {
                s.to_string()
            }
        })
        .collect()
}

pub fn route_path_matches(producer: &[String], consumer: &[String]) -> bool {
    producer.len() == consumer.len()
        && producer.iter().zip(consumer.iter()).all(|(a, b)| a == "*" || b == "*" || a == b)
}
