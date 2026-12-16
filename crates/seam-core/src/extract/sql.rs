//! SQL extractor: DDL producers (CREATE/ALTER TABLE) and raw-SQL consumers.
//!
//! Uses lightweight regex parsing (DDL + query refs) instead of a full grammar —
//! dependable for migrations and inline query strings, and cheap to run per edit.

use crate::extract::util::{line_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{ContractNode, NodeKind};
use crate::lazy_re::{group, group_end, group_start, LazyRe};

static RE_CREATE: LazyRe = LazyRe::new(
    r#"(?is)create\s+table\s+(?:if\s+not\s+exists\s+)?(?:["`]?[a-z_][a-z0-9_]*["`]?\.)?["`]?([a-z_][a-z0-9_]*)["`]?\s*\("#,
);
static RE_ALTER_ADD: LazyRe = LazyRe::new(
    r#"(?i)alter\s+table\s+(?:["`]?[a-z_][a-z0-9_]*["`]?\.)?["`]?([a-z_][a-z0-9_]*)["`]?\s+add\s+(?:column\s+)?(?:if\s+not\s+exists\s+)?["`]?([a-z_][a-z0-9_]*)["`]?\s*([^;\n]*)"#,
);
static RE_ALTER_DROP: LazyRe = LazyRe::new(
    r#"(?i)alter\s+table\s+(?:["`]?[a-z_][a-z0-9_]*["`]?\.)?["`]?([a-z_][a-z0-9_]*)["`]?\s+drop\s+(?:column\s+)?(?:if\s+exists\s+)?["`]?([a-z_][a-z0-9_]*)"#,
);
static RE_ALTER_RENAME: LazyRe = LazyRe::new(
    r#"(?i)alter\s+table\s+(?:["`]?[a-z_][a-z0-9_]*["`]?\.)?["`]?([a-z_][a-z0-9_]*)["`]?\s+rename\s+(?:column\s+)?["`]?([a-z_][a-z0-9_]*)["`]?\s+to\s+["`]?([a-z_][a-z0-9_]*)["`]?"#,
);
static RE_QUALIFIED: LazyRe = LazyRe::new(r#"\b([a-z_][a-z0-9_]*)\.([a-z_][a-z0-9_]*)\b"#);
static RE_TABLE: LazyRe =
    LazyRe::new(r#"(?i)\b(?:from|join|into|update)\s+["`]?([a-z_][a-z0-9_]*)"#);
static RE_TABLE_ALIAS: LazyRe = LazyRe::new(
    r#"(?i)\b(?:from|join)\s+["`]?([a-z_][a-z0-9_]*)["`]?(?:\s+(?:as\s+)?([a-z_][a-z0-9_]*))?"#,
);
static RE_SELECT: LazyRe = LazyRe::new(r#"(?is)\bselect\b(.*?)\bfrom\b"#);
static RE_INSERT_COLS: LazyRe =
    LazyRe::new(r#"(?is)\binsert\s+into\s+["`]?([a-z_][a-z0-9_]*)["`]?\s*\(([^)]*)\)"#);
static RE_UPDATE_SET: LazyRe =
    LazyRe::new(r#"(?is)\bupdate\s+["`]?([a-z_][a-z0-9_]*)["`]?\s+set\s+(.*?)(?:\bwhere\b|;|$)"#);
static RE_SQL_KEYWORD: LazyRe =
    LazyRe::new(r#"(?i)\b(select|insert|update|delete|create|alter|drop)\b"#);
static RE_IDENT: LazyRe = LazyRe::new(r#"^[a-z_][a-z0-9_]*$"#);

const CONSTRAINT_KEYWORDS: [&str; 11] = [
    "primary",
    "foreign",
    "unique",
    "constraint",
    "check",
    "key",
    "index",
    "exclude",
    "default",
    "partition",
    "fulltext",
];

const TABLE_ALIAS_STOPWORDS: [&str; 24] = [
    "where",
    "on",
    "join",
    "left",
    "right",
    "inner",
    "outer",
    "full",
    "cross",
    "order",
    "group",
    "having",
    "limit",
    "offset",
    "union",
    "set",
    "values",
    "returning",
    "using",
    "as",
    "and",
    "or",
    "lateral",
    "window",
];

/// Extractor for `.sql` files.
pub struct SqlExtractor;

impl ContractExtractor for SqlExtractor {
    fn lang(&self) -> Lang {
        Lang::Sql
    }

    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>) {
        extract_sql_file(file, text, out)
    }
}

pub fn looks_like_sql(s: &str) -> bool {
    RE_SQL_KEYWORD.is_match(s)
}

/// Remove `-- line` and `/* block */` comments so comment text is never parsed as identifiers.
pub fn strip_sql_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '-' && chars.peek() == Some(&'-') {
            for c3 in chars.by_ref() {
                if c3 == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut prev = '\0';
            for c3 in chars.by_ref() {
                if prev == '*' && c3 == '/' {
                    break;
                }
                prev = c3;
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Split a comma list at paren depth 0, returning each trimmed segment and the
/// byte offset of its first non-whitespace character inside `s`.
fn split_top_level_spans(s: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                push_span(&mut out, s, start, i);
                start = i + 1;
            }
            _ => {}
        }
    }
    push_span(&mut out, s, start, s.len());
    out
}

fn push_span(out: &mut Vec<(String, usize)>, s: &str, start: usize, end: usize) {
    let raw = &s[start..end];
    let trimmed = raw.trim();
    if !trimmed.is_empty() {
        let offset = start + (raw.len() - raw.trim_start().len());
        out.push((trimmed.to_string(), offset));
    }
}

/// Split a comma list at paren depth 0.
fn split_top_level(s: &str) -> Vec<String> {
    split_top_level_spans(s)
        .into_iter()
        .map(|(part, _)| part)
        .collect()
}

fn unquote(s: &str) -> String {
    s.trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '[' || c == ']')
        .to_string()
}

/// Parse CREATE TABLE / ALTER TABLE statements in `text` into Column nodes.
pub fn extract_ddl(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    // Parse suppression directives before comments are stripped.
    let ignores = IgnoreLines::parse(text);
    let text = strip_sql_comments(text);
    let text = text.as_str();
    for cap in RE_CREATE.captures_iter(text) {
        let table = group(&cap, 1).to_lowercase();
        let open = group_end(&cap, 0).saturating_sub(1); // position of '('
                                                         // find matching close paren
        let bytes = text.as_bytes();
        let mut depth = 0i32;
        let mut close = text.len();
        for (i, &b) in bytes.iter().enumerate().skip(open) {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &text[open + 1..close];
        for (coldef, offset) in split_top_level_spans(body) {
            let col_line = line_of(text, open + 1 + offset);
            if ignores.is_ignored(col_line) {
                continue;
            }
            let mut it = coldef.split_whitespace();
            let Some(first) = it.next() else { continue };
            let first_u = first.to_uppercase();
            if matches!(
                first_u.as_str(),
                "PRIMARY"
                    | "FOREIGN"
                    | "UNIQUE"
                    | "CONSTRAINT"
                    | "CHECK"
                    | "KEY"
                    | "INDEX"
                    | "EXCLUDE"
            ) {
                continue;
            }
            let col = unquote(first).to_lowercase();
            let ty = it.collect::<Vec<_>>().join(" ");
            out.push(ContractNode::new(
                NodeKind::Column,
                "sql",
                file,
                col_line,
                format!("{table}.{col}"),
                "present".to_string(),
                ty,
            ));
        }
    }
    for cap in RE_ALTER_ADD.captures_iter(text) {
        let table = group(&cap, 1).to_lowercase();
        let col = unquote(group(&cap, 2)).to_lowercase();
        if CONSTRAINT_KEYWORDS.contains(&col.as_str()) {
            // Column name matches a SQL keyword (primary, foreign, etc.)
            // This could be a legitimate column named after a keyword, but also
            // could be a constraint being added. Log for visibility but skip.
            tracing::debug!(
                table = %table,
                col = %col,
                "skipping column that matches SQL keyword (may be a constraint)"
            );
            continue;
        }
        let line = line_of(text, group_start(&cap, 0));
        if ignores.is_ignored(line) {
            continue;
        }
        out.push(ContractNode::new(
            NodeKind::Column,
            "sql",
            file,
            line,
            format!("{table}.{col}"),
            "present".to_string(),
            group(&cap, 3).trim().to_string(),
        ));
    }
    for cap in RE_ALTER_DROP.captures_iter(text) {
        let table = group(&cap, 1).to_lowercase();
        let col = unquote(group(&cap, 2)).to_lowercase();
        if CONSTRAINT_KEYWORDS.contains(&col.as_str()) {
            // Column name matches a SQL keyword (primary, foreign, etc.)
            // This could be a legitimate column named after a keyword, but also
            // could be a constraint being dropped. Log for visibility but skip.
            tracing::debug!(
                table = %table,
                col = %col,
                "skipping column drop that matches SQL keyword (may be a constraint)"
            );
            continue;
        }
        let line = line_of(text, group_start(&cap, 0));
        if ignores.is_ignored(line) {
            continue;
        }
        out.push(ContractNode::new(
            NodeKind::Column,
            "sql",
            file,
            line,
            format!("{table}.{col}"),
            "dropped".to_string(),
            String::new(),
        ));
    }
    for cap in RE_ALTER_RENAME.captures_iter(text) {
        let table = group(&cap, 1).to_lowercase();
        let old = unquote(group(&cap, 2)).to_lowercase();
        let new = unquote(group(&cap, 3)).to_lowercase();
        let line = line_of(text, group_start(&cap, 0));
        if ignores.is_ignored(line) {
            continue;
        }
        out.push(ContractNode::new(
            NodeKind::Column,
            "sql",
            file,
            line,
            format!("{table}.{old}"),
            "dropped".to_string(),
            String::new(),
        ));
        out.push(ContractNode::new(
            NodeKind::Column,
            "sql",
            file,
            line,
            format!("{table}.{new}"),
            "present".to_string(),
            String::new(),
        ));
    }
}

/// Extract (table, column) references from a SQL query string.
pub fn refs_in_query(sql: &str) -> Vec<(String, String)> {
    let sql = strip_sql_comments(sql);
    let sql = sql.as_str();
    let mut refs: Vec<(String, String)> = Vec::new();
    let mut push = |t: String, c: String| {
        let t = t.to_lowercase();
        let c = c.to_lowercase();
        if !t.is_empty() && !c.is_empty() && !refs.contains(&(t.clone(), c.clone())) {
            refs.push((t, c));
        }
    };

    // tables mentioned
    let tables: Vec<String> = RE_TABLE
        .captures_iter(sql)
        .into_iter()
        .map(|c| group(&c, 1).to_lowercase())
        .collect();

    // alias -> table map so `SELECT u.id FROM users u` resolves to users.id
    let mut aliases: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for cap in RE_TABLE_ALIAS.captures_iter(sql) {
        let real = group(&cap, 1).to_lowercase();
        let alias = group(&cap, 2).to_lowercase();
        if !alias.is_empty() && alias != real && !TABLE_ALIAS_STOPWORDS.contains(&alias.as_str()) {
            aliases.insert(alias, real);
        }
    }

    // qualified refs: t.col (resolve SQL aliases back to the real table)
    for cap in RE_QUALIFIED.captures_iter(sql) {
        let prefix = group(&cap, 1).to_lowercase();
        let table = if tables.contains(&prefix) {
            prefix
        } else if let Some(real) = aliases.get(&prefix) {
            real.clone()
        } else {
            prefix
        };
        push(table, group(&cap, 2).to_string());
    }

    // SELECT list bare columns (only safe when a single table is referenced)
    if let Some(cap) = RE_SELECT.captures(sql) {
        if tables.len() == 1 {
            for item in split_top_level(group(&cap, 1)) {
                let item = item.split_whitespace().next().unwrap_or("");
                let item = unquote(item);
                if item != "*" && RE_IDENT.is_match(&item) {
                    if let Some(t0) = tables.first() {
                        push(t0.clone(), item);
                    }
                }
            }
        }
    }

    // INSERT INTO t (a, b, ...)
    for cap in RE_INSERT_COLS.captures_iter(sql) {
        let t = group(&cap, 1).to_lowercase();
        for col in split_top_level(group(&cap, 2)) {
            let col = unquote(col.split_whitespace().next().unwrap_or(""));
            if RE_IDENT.is_match(&col) {
                push(t.clone(), col);
            }
        }
    }

    // UPDATE t SET a = ..., b = ...
    for cap in RE_UPDATE_SET.captures_iter(sql) {
        let t = group(&cap, 1).to_lowercase();
        for assign in split_top_level(group(&cap, 2)) {
            let col = assign.split('=').next().unwrap_or("");
            let col = unquote(col.split_whitespace().last().unwrap_or(""));
            if RE_IDENT.is_match(&col) {
                push(t.clone(), col);
            }
        }
    }

    refs
}

/// Emit SqlRef consumer nodes for a SQL-looking string literal in code.
pub fn push_sql_string_refs(
    file: &str,
    lang: &str,
    _text: &str,
    line: u32,
    sql: &str,
    out: &mut Vec<ContractNode>,
) {
    for (t, c) in refs_in_query(sql) {
        out.push(ContractNode::new(
            NodeKind::SqlRef,
            lang,
            file,
            line,
            format!("{t}.{c}"),
            t,
            c,
        ));
    }
}

/// Extract from a .sql file: DDL producers + query refs (consumers).
pub fn extract_sql_file(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    extract_ddl(file, text, out);
    for (t, c) in refs_in_query(text) {
        out.push(ContractNode::new(
            NodeKind::SqlRef,
            "sql",
            file,
            1,
            format!("{t}.{c}"),
            t,
            c,
        ));
    }
}
