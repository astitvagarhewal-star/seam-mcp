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

use crate::extract::util::line_of;
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{ContractNode, NodeKind};
use crate::lazy_re::{group, group_end, group_start, LazyRe};

static RE_MODEL: LazyRe = LazyRe::new(r#"(?m)^\s*model\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{"#);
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
    let models: Vec<&str> = RE_MODEL
        .captures_iter(text)
        .iter()
        .map(|cap| group(cap, 1))
        .collect();
    for cap in RE_MODEL.captures_iter(text) {
        let model = group(&cap, 1);
        let open = group_end(&cap, 0).saturating_sub(1); // position of '{'
        let end = block_end(text, open);
        let body = &text[open + 1..end];
        let table = RE_TABLE_MAP
            .captures(body)
            .map(|c| group(&c, 1).to_lowercase())
            .unwrap_or_else(|| model.to_lowercase());
        let line = line_of(text, group_start(&cap, 0));
        for fcap in RE_FIELD.captures_iter(body) {
            let field = group(&fcap, 1);
            let fline = line_of(text, open + 1 + group_start(&fcap, 0));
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
            // relation fields point at another model and have no DB column
            if rest.contains("@relation") || models.contains(&base_ty) {
                continue;
            }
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
