//! Env/config extractors: `.env*` files and docker-compose `environment:` keys
//! are producers; code reads are consumers (extracted by the lang extractors).
//!
//! SECURITY: only the variable KEY is ever extracted. The value slice is bound
//! to `_value` at `split_once('=')` and dropped immediately — it never enters
//! a `ContractNode`, SQLite, or any MCP tool payload.

use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{ContractNode, NodeKind};
use crate::lazy_re::{group, LazyRe};

static RE_ENV_KEY: LazyRe = LazyRe::new(r"^[A-Za-z_][A-Za-z0-9_]*$");
static RE_COMPOSE_LIST: LazyRe = LazyRe::new(r"^\s*-\s*([A-Za-z_][A-Za-z0-9_]*)(?:=.*)?$");
static RE_COMPOSE_MAP: LazyRe = LazyRe::new(r"^\s*([A-Za-z_][A-Za-z0-9_]*)\s*:");
static RE_ENV_HEADER: LazyRe = LazyRe::new(r"^(\s*)environment\s*:\s*$");

/// Extractor for `.env*` files (and, via `Lang::Yaml`, compose `environment:` blocks).
pub struct EnvExtractor(pub Lang);

impl ContractExtractor for EnvExtractor {
    fn lang(&self) -> Lang {
        self.0
    }

    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>) {
        match self.0 {
            Lang::Yaml => extract_yaml_file(file, text, out),
            _ => extract_env_file(file, text, out),
        }
    }
}

/// `.env` / `.env.example`: KEY=VALUE lines (values are never stored — secrets stay out of the index).
pub fn extract_env_file(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        // Split at the FIRST '='; the value half is dropped right here and is
        // never stored in SQLite nor returned in any tool output.
        let Some((key, _value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if RE_ENV_KEY.is_match(key) {
            out.push(ContractNode::new(
                NodeKind::EnvKey,
                "env",
                file,
                i as u32 + 1,
                key.to_string(),
                "env-file".to_string(),
                String::new(),
            ));
        }
    }
}

/// YAML (docker-compose etc.): keys under any `environment:` block.
pub fn extract_yaml_file(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let mut env_indent: Option<usize> = None;
    for (i, line) in text.lines().enumerate() {
        if let Some(cap) = RE_ENV_HEADER.captures(line) {
            env_indent = Some(group(&cap, 1).len());
            continue;
        }
        let Some(indent) = env_indent else { continue };
        let cur_indent = line.len() - line.trim_start().len();
        if cur_indent <= indent && !line.trim().is_empty() {
            env_indent = None; // left the environment block
            continue;
        }
        let key = RE_COMPOSE_LIST
            .captures(line)
            .map(|c| group(&c, 1).to_string())
            .or_else(|| {
                RE_COMPOSE_MAP
                    .captures(line)
                    .map(|c| group(&c, 1).to_string())
            });
        if let Some(key) = key {
            out.push(ContractNode::new(
                NodeKind::EnvKey,
                "yaml",
                file,
                i as u32 + 1,
                key,
                "compose".to_string(),
                String::new(),
            ));
        }
    }
}
