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

use crate::extract::util::{line_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{ContractNode, NodeKind};
use crate::lazy_re::{group, group_end, group_start, LazyRe};
use std::collections::HashSet;

static RE_MODEL: LazyRe = LazyRe::new(r#"(?m)^\s*model\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{"#);
static RE_ENUM: LazyRe = LazyRe::new(r#"(?m)^\s*enum\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{"#);
static RE_FIELD: LazyRe = LazyRe::new(r#"(?m)^\s*([A-Za-z_][A-Za-z0-9_]*)\s+(\S[^\n]*)"#);
static RE_MAP: LazyRe = LazyRe::new(r#"@map\(\s*"([^"]+)""#);
static RE_TABLE_MAP: LazyRe = LazyRe::new(r#"@@map\(\s*"([^"]+)""#);
static RE_BLOCK_ATTR: LazyRe = LazyRe::new(r#"(?m)^\s*@"#);

/// Extractor for `*.prisma` files.
pub struct PrismaExtractor;

impl ContractExtractor for PrismaExtractor {
    fn lang(&self) -> Lang {
        Lang::Prisma
    }

    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>) {
        extract(file, text, out)
    }
}

/// Find the matching close brace for the `{` at byte offset `open`, ignoring
/// braces inside strings, line comments (`//`), and block comments (`/* */`).
fn block_end(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut i = open;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut in_string: Option<u8> = None;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            if b == b'*' && bytes.get(i + 1) == Some(&b'/') {
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(q) = in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_string = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                in_line_comment = true;
                i += 2;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                in_block_comment = true;
                i += 2;
            }
            b'"' => {
                in_string = Some(b'"');
                i += 1;
            }
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    text.len()
}

/// Blank out `//` line comments and `/* ... */` block comments while preserving
/// byte offsets and newlines, so line numbers and `seam-ignore` anchoring stay
/// exact. String literals are preserved verbatim so a `//` inside a default
/// value never truncates a field.
fn strip_prisma_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut buf = bytes.to_vec();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                buf[i] = b' ';
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            buf[i] = b' ';
            buf[i + 1] = b' ';
            i += 2;
            while i < bytes.len() {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    buf[i] = b' ';
                    buf[i + 1] = b' ';
                    i += 2;
                    break;
                }
                if bytes[i] != b'\n' {
                    buf[i] = b' ';
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    String::from_utf8(buf).unwrap_or_else(|_| text.to_string())
}

/// Collect the names of declared `enum` types (not their members): enum-typed
/// model fields are persisted/serialized as strings on the wire.
fn enum_names(text: &str) -> HashSet<String> {
    RE_ENUM
        .captures_iter(text)
        .iter()
        .map(|cap| group(cap, 1).to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    // Comments are blanked (offsets preserved) before any regex runs, so a
    // commented-out `model`/field never becomes a contract and an `@map(...)`
    // mentioned in a trailing comment never renames a column.
    let clean = strip_prisma_comments(text);
    let ignores = IgnoreLines::parse(text);
    let models: Vec<String> = RE_MODEL
        .captures_iter(&clean)
        .iter()
        .map(|cap| group(cap, 1).to_string())
        .collect();
    let enums = enum_names(&clean);
    for cap in RE_MODEL.captures_iter(&clean) {
        let model = group(&cap, 1);
        let open = group_end(&cap, 0).saturating_sub(1); // position of '{'
        let end = block_end(&clean, open);
        let body = &clean[open + 1..end];
        let table = RE_TABLE_MAP
            .captures(body)
            .map(|c| group(&c, 1).to_lowercase())
            .unwrap_or_else(|| model.to_lowercase());
        let line = line_of(text, group_start(&cap, 0));
        if ignores.is_ignored(line) {
            continue;
        }
        for fcap in RE_FIELD.captures_iter(body) {
            let field = group(&fcap, 1);
            // Anchor on the field name itself: `^\s*` can swallow the newline
            // that precedes it, so the match start is not the field's line.
            let fline = line_of(text, open + 1 + group_start(&fcap, 1));
            if ignores.is_ignored(fline) {
                continue;
            }
            // skip block attributes (@@...) — RE_FIELD requires an identifier then a
            // type token, which @@ lines don't match, but be explicit anyway
            if RE_BLOCK_ATTR.is_match(group(&fcap, 0)) {
                continue;
            }
            let rest = group(&fcap, 2);
            let col = RE_MAP
                .captures(rest)
                .map(|c| group(&c, 1).to_lowercase())
                .unwrap_or_else(|| field.to_lowercase());
            let ty = rest.split_whitespace().next().unwrap_or("").to_string();
            let base_ty = ty.trim_end_matches('?');
            let elem_ty = base_ty.trim_end_matches("[]");
            // relation fields point at another model and have no DB column
            if rest.contains("@relation")
                || models.iter().any(|m| m == base_ty)
                || models.iter().any(|m| m == elem_ty)
            {
                continue;
            }
            // Prisma enums are persisted/serialized as strings on the wire.
            let detail = if enums.contains(base_ty) || enums.contains(elem_ty) {
                if ty.ends_with('?') {
                    "String?".to_string()
                } else if base_ty.ends_with("[]") {
                    "String[]".to_string()
                } else {
                    "String".to_string()
                }
            } else {
                ty
            };
            out.push(ContractNode::new(
                NodeKind::Column,
                "prisma",
                file,
                fline.max(line),
                format!("{table}.{col}"),
                "present".to_string(),
                detail,
            ));
        }
    }
}
