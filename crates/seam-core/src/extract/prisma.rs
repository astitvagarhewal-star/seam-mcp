//! Prisma schema extractor: `model` blocks are column producers.
//!
//! ```prisma
//! model User {
//!   id    Int    @id
//!   email String @map("email_address")
//!   @@map("users")
//! }
//! ```
//! emits Column nodes named `users.email_address` (shape "present") — the wire
//! column name honors `@map(...)`, the table honors `@@map(...)` (default: the
//! lowercased model name). Regex-based like the SQL extractor: dependable for
//! schema files and cheap to run per edit.

use crate::ir::{ContractNode, NodeKind};
use regex::Regex;
use std::sync::LazyLock;

static RE_MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^\s*model\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{"#).unwrap());
static RE_FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^\s*([a-z_][a-z0-9_]*)\s+(\S[^\n]*)"#).unwrap());
static RE_MAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"@map\(\s*"([^"]+)""#).unwrap());
static RE_TABLE_MAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"@@map\(\s*"([^"]+)""#).unwrap());
static RE_BLOCK_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^\s*@@"#).unwrap());

fn line_of(text: &str, byte_offset: usize) -> u32 {
    text[..byte_offset.min(text.len())].matches('\n').count() as u32 + 1
}

/// Find the matching close brace for the `{` at byte offset `open`.
fn block_end(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    text.len()
}

pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    for cap in RE_MODEL.captures_iter(text) {
        let model = &cap[1];
        let open = cap.get(0).unwrap().end() - 1; // position of '{'
        let end = block_end(text, open);
        let body = &text[open + 1..end];
        let table = RE_TABLE_MAP
            .captures(body)
            .map(|c| c[1].to_lowercase())
            .unwrap_or_else(|| model.to_lowercase());
        let line = line_of(text, cap.get(0).unwrap().start());
        for fcap in RE_FIELD.captures_iter(body) {
            let field = &fcap[1];
            let fline = line_of(text, open + 1 + fcap.get(0).unwrap().start());
            // skip block attributes (@@...) — RE_FIELD requires an identifier then a
            // capitalized type, which @@ lines don't match, but be explicit anyway
            if RE_BLOCK_ATTR.is_match(fcap.get(0).unwrap().as_str()) {
                continue;
            }
            let rest = &fcap[2];
            let col = RE_MAP
                .captures(rest)
                .map(|c| c[1].to_lowercase())
                .unwrap_or_else(|| field.to_lowercase());
            let ty = rest.split_whitespace().next().unwrap_or("").to_string();
            out.push(ContractNode::new(
                NodeKind::Column,
                "prisma",
                file,
                fline.max(line),
                format!("{table}.{col}"),
                "present".to_string(),
                ty,
            ));
        }
    }
}
