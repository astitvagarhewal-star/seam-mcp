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
static RE_ENV_HEADER: LazyRe = LazyRe::new(r"^(\s*)environment\s*:\s*(.*)$");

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
    // A quoted value may span lines (PEM keys, JSON blobs). Track the open
    // quote so the continuation lines are not mistaken for `KEY=value` pairs.
    let mut open_quote: Option<char> = None;
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(quote) = open_quote {
            if line.ends_with(quote) {
                open_quote = None;
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = match line.strip_prefix("export") {
            Some(rest) if rest.chars().next().is_some_and(char::is_whitespace) => rest.trim_start(),
            _ => line,
        };
        // Split at the FIRST '='; the value half is dropped right here and is
        // never stored in SQLite nor returned in any tool output.
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim_start();
        if let Some(quote) = value.chars().next().filter(|c| *c == '"' || *c == '\'') {
            // Only treat this as a multi-line value when a later line actually
            // closes the quote; a stray unterminated quote must not swallow the
            // rest of the file.
            if (value.len() < 2 || !value[1..].ends_with(quote))
                && text
                    .lines()
                    .skip(i + 1)
                    .any(|l| l.trim_end().ends_with(quote))
            {
                open_quote = Some(quote);
            }
        }
        let key = key.trim().trim_matches(|c| c == '"' || c == '\'');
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

/// Extract the env-var key from one compose `environment:` entry, accepting
/// map (`KEY: value`), list (`- KEY=value`), quoted (`- "KEY=value"`), and
/// value-less (`- KEY`) forms.
fn parse_compose_env_key(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let item = if let Some(rest) = trimmed.strip_prefix('-') {
        rest.trim_start()
    } else {
        trimmed
    };
    if item.is_empty() {
        return None;
    }
    let raw_key = if let Some((k, _)) = item.split_once('=') {
        k
    } else if let Some((k, _)) = item.split_once(':') {
        k
    } else {
        item
    };
    let key = raw_key.trim().trim_matches(|c| c == '"' || c == '\'');
    if RE_ENV_KEY.is_match(key) {
        Some(key.to_string())
    } else {
        None
    }
}

/// Split a YAML flow collection body on top-level commas, respecting quoted
/// strings and nested `[]`/`{}` so values like `A="x,y"` stay intact.
fn split_flow_items(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' && q == '"' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let last = s[start..].trim();
    if !last.is_empty() {
        out.push(last);
    }
    out
}

/// YAML (docker-compose etc.): keys under any `environment:` block, including
/// inline `environment: [A=1, B=2]` / `environment: {A: 1}` forms.
pub fn extract_yaml_file(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let mut env_indent: Option<usize> = None;
    for (i, line) in text.lines().enumerate() {
        if let Some(cap) = RE_ENV_HEADER.captures(line) {
            let inline = group(&cap, 2).trim();
            if inline.is_empty() {
                env_indent = Some(group(&cap, 1).len());
            } else {
                env_indent = None;
                let is_list = inline.starts_with('[') && inline.ends_with(']');
                let is_map = inline.starts_with('{') && inline.ends_with('}');
                if is_list || is_map {
                    let inner = &inline[1..inline.len() - 1];
                    for item in split_flow_items(inner) {
                        let item = item.trim();
                        if item.is_empty() {
                            continue;
                        }
                        let raw_key = if is_list {
                            item.split_once('=').map(|(k, _)| k).unwrap_or(item)
                        } else {
                            item.split_once(':').map(|(k, _)| k).unwrap_or(item)
                        };
                        let key = raw_key.trim().trim_matches(|c| c == '"' || c == '\'');
                        if RE_ENV_KEY.is_match(key) {
                            out.push(ContractNode::new(
                                NodeKind::EnvKey,
                                "yaml",
                                file,
                                i as u32 + 1,
                                key.to_string(),
                                "compose-inline".to_string(),
                                String::new(),
                            ));
                        }
                    }
                }
            }
            continue;
        }
        let Some(indent) = env_indent else { continue };
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cur_indent = line.len() - line.trim_start().len();
        if cur_indent <= indent {
            env_indent = None; // left the environment block
            continue;
        }
        if let Some(key) = parse_compose_env_key(line) {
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
