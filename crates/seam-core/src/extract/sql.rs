//! SQL extractor: DDL producers (CREATE/ALTER TABLE) and raw-SQL consumers.
//!
//! Uses lightweight regex parsing (DDL + query refs) instead of a full grammar —
//! dependable for migrations and inline query strings, and cheap to run per edit.

use crate::ir::{ContractNode, NodeKind};
use regex::Regex;
use std::sync::LazyLock;

static RE_CREATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)create\s+table\s+(?:if\s+not\s+exists\s+)?["`]?([a-z_][a-z0-9_]*)["`]?\s*\("#).unwrap()
});
static RE_ALTER_ADD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)alter\s+table\s+["`]?([a-z_][a-z0-9_]*)["`]?\s+add\s+(?:column\s+)?["`]?([a-z_][a-z0-9_]*)["`]?\s*([^;]*)"#).unwrap()
});
static RE_ALTER_DROP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)alter\s+table\s+["`]?([a-z_][a-z0-9_]*)["`]?\s+drop\s+(?:column\s+)?["`]?([a-z_][a-z0-9_]*)"#).unwrap()
});
static RE_QUALIFIED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\b([a-z_][a-z0-9_]*)\.([a-z_][a-z0-9_]*)\b"#).unwrap());
static RE_TABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?:from|join|into|update)\s+["`]?([a-z_][a-z0-9_]*)"#).unwrap()
});
static RE_SELECT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)\bselect\b(.*?)\bfrom\b"#).unwrap());
static RE_INSERT_COLS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\binsert\s+into\s+["`]?([a-z_][a-z0-9_]*)["`]?\s*\(([^)]*)\)"#).unwrap()
});
static RE_UPDATE_SET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bupdate\s+["`]?([a-z_][a-z0-9_]*)["`]?\s+set\s+(.*?)(?:\bwhere\b|;|$)"#).unwrap()
});
static RE_SQL_KEYWORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(select|insert|update|delete|create|alter|drop)\b"#).unwrap());
static RE_IDENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^[a-z_][a-z0-9_]*$"#).unwrap());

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

fn line_of(text: &str, byte_offset: usize) -> u32 {
    text[..byte_offset.min(text.len())].matches('\n').count() as u32 + 1
}

/// Split a comma list at paren depth 0.
fn split_top_level(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '[' || c == ']').to_string()
}

/// Parse CREATE TABLE / ALTER TABLE statements in `text` into Column nodes.
pub fn extract_ddl(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let text = strip_sql_comments(text);
    let text = text.as_str();
    for cap in RE_CREATE.captures_iter(text) {
        let table = cap[1].to_lowercase();
        let open = cap.get(0).unwrap().end() - 1; // position of '('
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
        let line = line_of(text, cap.get(0).unwrap().start());
        for coldef in split_top_level(body) {
            let mut it = coldef.split_whitespace();
            let Some(first) = it.next() else { continue };
            let first_u = first.to_uppercase();
            if matches!(
                first_u.as_str(),
                "PRIMARY" | "FOREIGN" | "UNIQUE" | "CONSTRAINT" | "CHECK" | "KEY" | "INDEX" | "EXCLUDE"
            ) {
                continue;
            }
            let col = unquote(first).to_lowercase();
            let ty = it.collect::<Vec<_>>().join(" ");
            out.push(ContractNode::new(
                NodeKind::Column,
                "sql",
                file,
                line,
                format!("{table}.{col}"),
                "present".to_string(),
                ty,
            ));
        }
    }
    for cap in RE_ALTER_ADD.captures_iter(text) {
        let table = cap[1].to_lowercase();
        let col = cap[2].to_lowercase();
        out.push(ContractNode::new(
            NodeKind::Column,
            "sql",
            file,
            line_of(text, cap.get(0).unwrap().start()),
            format!("{table}.{col}"),
            "present".to_string(),
            cap[3].trim().to_string(),
        ));
    }
    for cap in RE_ALTER_DROP.captures_iter(text) {
        let table = cap[1].to_lowercase();
        let col = cap[2].to_lowercase();
        out.push(ContractNode::new(
            NodeKind::Column,
            "sql",
            file,
            line_of(text, cap.get(0).unwrap().start()),
            format!("{table}.{col}"),
            "dropped".to_string(),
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

    // qualified refs: t.col
    for cap in RE_QUALIFIED.captures_iter(sql) {
        push(cap[1].to_string(), cap[2].to_string());
    }

    // tables mentioned
    let tables: Vec<String> = RE_TABLE
        .captures_iter(sql)
        .map(|c| c[1].to_lowercase())
        .collect();

    // SELECT list bare columns (only safe when a single table is referenced)
    if let Some(cap) = RE_SELECT.captures(sql) {
        if tables.len() == 1 {
            for item in split_top_level(&cap[1]) {
                let item = item.split_whitespace().next().unwrap_or("");
                let item = unquote(item);
                if item != "*" && RE_IDENT.is_match(&item) {
                    push(tables[0].clone(), item);
                }
            }
        }
    }

    // INSERT INTO t (a, b, ...)
    for cap in RE_INSERT_COLS.captures_iter(sql) {
        let t = cap[1].to_lowercase();
        for col in split_top_level(&cap[2]) {
            let col = unquote(col.split_whitespace().next().unwrap_or(""));
            if RE_IDENT.is_match(&col) {
                push(t.clone(), col);
            }
        }
    }

    // UPDATE t SET a = ..., b = ...
    for cap in RE_UPDATE_SET.captures_iter(sql) {
        let t = cap[1].to_lowercase();
        for assign in split_top_level(&cap[2]) {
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
pub fn push_sql_string_refs(file: &str, lang: &str, _text: &str, line: u32, sql: &str, out: &mut Vec<ContractNode>) {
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
