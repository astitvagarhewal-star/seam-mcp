//! SQL extractor: DDL producers (CREATE/ALTER/DROP TABLE, CREATE TYPE ENUM)
//! and raw-SQL consumers.
//!
//! DDL is parsed with a lightweight tokenizer + statement walker rather than a
//! full grammar, which keeps migrations across PostgreSQL, MySQL, and SQLite
//! dependable without a compiler dependency. Statements are replayed in source
//! order so table/column state follows `CREATE TABLE` → `ALTER TABLE` →
//! `RENAME` → `DROP` sequences:
//!
//! - `CREATE TABLE [IF NOT EXISTS]` columns (inline `--` / `/* */` comments,
//!   composite `PRIMARY KEY`/`FOREIGN KEY`/`UNIQUE`/`CHECK` constraints skipped)
//! - `CREATE TYPE ... AS ENUM (...)` emits an `enum` node plus `Type.VALUE`
//!   `enum_value` nodes (identical to the GraphQL/Protobuf enum convention)
//! - `ALTER TABLE ... ADD/DROP [COLUMN] [IF [NOT] EXISTS]`
//! - `ALTER TABLE ... RENAME [COLUMN] old TO new` and `RENAME TO new_table`
//! - `ALTER TABLE ... ALTER [COLUMN] col TYPE ... | SET NOT NULL | DROP NOT NULL`
//!   (plus MySQL `MODIFY` / `CHANGE [COLUMN]`)
//! - `DROP TABLE [IF EXISTS] table [, ...] [CASCADE|RESTRICT]`
//! - `seam-ignore` directives suppress the anchored column/enum/value node.

use crate::extract::util::{line_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{ContractNode, NodeKind};
use crate::lazy_re::{group, LazyRe};
use std::collections::HashMap;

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

const CREATE_CONSTRAINT_KEYWORDS: [&str; 14] = [
    "primary",
    "foreign",
    "unique",
    "constraint",
    "check",
    "key",
    "index",
    "exclude",
    "fulltext",
    "spatial",
    "period",
    "partition",
    "like",
    "distributed",
];

const ALTER_CONSTRAINT_KEYWORDS: [&str; 15] = [
    "primary",
    "foreign",
    "unique",
    "constraint",
    "check",
    "key",
    "index",
    "exclude",
    "fulltext",
    "spatial",
    "period",
    "partition",
    "default",
    "references",
    "using",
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

/// Replace `-- line` and `/* block */` comments with spaces while preserving
/// the exact byte length and newlines of the input. This keeps `line_of`
/// offsets accurate and prevents tokens/identifiers on either side of a
/// comment from merging. Single-quoted strings, quoted identifiers, and
/// PostgreSQL dollar-quoted strings are preserved verbatim so comment markers
/// inside literals never truncate a statement.
pub fn strip_sql_comments(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut buf = bytes.to_vec();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    if bytes.get(i + 1) == Some(&b'\'') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'"' || b == b'`' {
            let quote = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if bytes.get(i + 1) == Some(&quote) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'$' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'$') {
                let Some(delim) = s.get(i..=j) else {
                    i += 1;
                    continue;
                };
                let mut k = j + 1;
                let mut end = s.len();
                while k < s.len() {
                    let Some(rest) = s.get(k..) else { break };
                    if rest.starts_with(delim) {
                        end = k + delim.len();
                        break;
                    }
                    let Some(ch) = rest.chars().next() else { break };
                    k += ch.len_utf8();
                }
                i = end;
                continue;
            }
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            while i < bytes.len() && bytes[i] != b'\n' {
                buf[i] = b' ';
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            buf[i] = b' ';
            if i + 1 < bytes.len() {
                buf[i + 1] = b' ';
            }
            i += 2;
            while i < bytes.len() {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    buf[i] = b' ';
                    if i + 1 < bytes.len() {
                        buf[i + 1] = b' ';
                    }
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
    String::from_utf8(buf).unwrap_or_else(|_| s.to_string())
}

// ---------------------------------------------------------------------------
// SQL tokenizer
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokKind {
    Word,
    QuotedIdent,
    Str,
    Punct,
    Other,
}

#[derive(Clone, Debug)]
struct Tok {
    kind: TokKind,
    start: usize,
    end: usize,
}

fn tokenize_sql(src: &str) -> Vec<Tok> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if b == b'\'' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    if bytes.get(i + 1) == Some(&b'\'') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(Tok {
                kind: TokKind::Str,
                start,
                end: i,
            });
            continue;
        }
        if b == b'"' || b == b'`' {
            let quote = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if bytes.get(i + 1) == Some(&quote) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(Tok {
                kind: TokKind::QuotedIdent,
                start,
                end: i,
            });
            continue;
        }
        if b == b'[' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b']' {
                    if bytes.get(i + 1) == Some(&b']') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(Tok {
                kind: TokKind::QuotedIdent,
                start,
                end: i,
            });
            continue;
        }
        if b == b'$' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'$') {
                if let Some(delim) = src.get(i..=j) {
                    let mut k = j + 1;
                    let mut end = src.len();
                    while k < src.len() {
                        let Some(rest) = src.get(k..) else { break };
                        if rest.starts_with(delim) {
                            end = k + delim.len();
                            break;
                        }
                        let Some(ch) = rest.chars().next() else { break };
                        k += ch.len_utf8();
                    }
                    i = end;
                    out.push(Tok {
                        kind: TokKind::Str,
                        start,
                        end: i,
                    });
                    continue;
                }
            }
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            out.push(Tok {
                kind: TokKind::Word,
                start,
                end: i,
            });
            continue;
        }
        if b.is_ascii_digit() {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                i += 1;
            }
            out.push(Tok {
                kind: TokKind::Other,
                start,
                end: i,
            });
            continue;
        }
        if b.is_ascii() {
            out.push(Tok {
                kind: TokKind::Punct,
                start,
                end: i + 1,
            });
            i += 1;
        } else {
            let len = src
                .get(i..)
                .and_then(|rest| rest.chars().next())
                .map(char::len_utf8)
                .unwrap_or(1);
            out.push(Tok {
                kind: TokKind::Other,
                start,
                end: i + len,
            });
            i += len;
        }
    }
    out
}

fn tok_text<'a>(src: &'a str, tok: &Tok) -> &'a str {
    src.get(tok.start..tok.end).unwrap_or("")
}

fn is_punct_token(src: &str, tok: &Tok, ch: char) -> bool {
    tok.kind == TokKind::Punct && tok_text(src, tok).starts_with(ch)
}

fn tok_is_word(src: &str, tok: &Tok, word: &str) -> bool {
    tok.kind == TokKind::Word && tok_text(src, tok).eq_ignore_ascii_case(word)
}

fn tok_word_upper(src: &str, tok: &Tok) -> Option<String> {
    if tok.kind == TokKind::Word {
        Some(tok_text(src, tok).to_ascii_uppercase())
    } else {
        None
    }
}

fn tok_at_is_word(src: &str, tokens: &[Tok], idx: usize, word: &str) -> bool {
    tokens
        .get(idx)
        .is_some_and(|tok| tok_is_word(src, tok, word))
}

fn consume_word(src: &str, tokens: &[Tok], i: &mut usize, word: &str) -> bool {
    if tok_at_is_word(src, tokens, *i, word) {
        *i += 1;
        true
    } else {
        false
    }
}

fn consume_if_exists(src: &str, tokens: &[Tok], i: &mut usize) -> bool {
    if !consume_word(src, tokens, i, "IF") {
        return false;
    }
    let _ = consume_word(src, tokens, i, "NOT");
    let _ = consume_word(src, tokens, i, "EXISTS");
    true
}

fn unquote_sql_ident_token(src: &str, tok: &Tok) -> String {
    let raw = tok_text(src, tok);
    if tok.kind != TokKind::QuotedIdent {
        return raw.to_ascii_lowercase();
    }
    let mut chars = raw.chars();
    let Some(open) = chars.next() else {
        return String::new();
    };
    let close = if open == '[' { ']' } else { open };
    let inner = if raw.starts_with(open) && raw.ends_with(close) {
        raw.get(open.len_utf8()..raw.len().saturating_sub(close.len_utf8()))
            .unwrap_or("")
    } else {
        raw
    };
    let doubled = format!("{close}{close}");
    inner
        .replace(&doubled, &close.to_string())
        .to_ascii_lowercase()
}

/// Parse one identifier (possibly schema/db qualified: `public.users`,
/// `"My Schema"."Users"`, `[dbo].[users]`), returning the final segment.
fn parse_ident(src: &str, tokens: &[Tok], i: &mut usize) -> Option<String> {
    let tok = tokens.get(*i)?;
    if !matches!(tok.kind, TokKind::Word | TokKind::QuotedIdent) {
        return None;
    }
    let mut name = unquote_sql_ident_token(src, tok);
    *i += 1;
    while *i + 1 < tokens.len()
        && is_punct_token(src, &tokens[*i], '.')
        && matches!(tokens[*i + 1].kind, TokKind::Word | TokKind::QuotedIdent)
    {
        name = unquote_sql_ident_token(src, &tokens[*i + 1]);
        *i += 2;
    }
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

fn slice_tokens(src: &str, tokens: &[Tok]) -> String {
    let Some(first) = tokens.first() else {
        return String::new();
    };
    let Some(last) = tokens.last() else {
        return String::new();
    };
    let raw = src.get(first.start..last.end).unwrap_or("");
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn split_top_level_ranges(src: &str, tokens: &[Tok]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (idx, tok) in tokens.iter().enumerate() {
        if is_punct_token(src, tok, '(') {
            depth += 1;
        } else if is_punct_token(src, tok, ')') {
            if depth > 0 {
                depth -= 1;
            }
        } else if is_punct_token(src, tok, ',') && depth == 0 {
            if start < idx {
                out.push((start, idx));
            }
            start = idx + 1;
        }
    }
    if start < tokens.len() {
        out.push((start, tokens.len()));
    }
    out
}

fn find_matching_paren(src: &str, tokens: &[Tok], open: usize) -> Option<usize> {
    if !tokens
        .get(open)
        .is_some_and(|tok| is_punct_token(src, tok, '('))
    {
        return None;
    }
    let mut depth = 0i32;
    for (idx, tok) in tokens.iter().enumerate().skip(open) {
        if is_punct_token(src, tok, '(') {
            depth += 1;
        } else if is_punct_token(src, tok, ')') {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// DDL extraction with in-file migration replay
// ---------------------------------------------------------------------------

struct DdlCtx<'a> {
    file: &'a str,
    stripped: &'a str,
    ignores: &'a IgnoreLines,
}

/// table -> ordered `(column, detail)` state replayed across statements.
type TableState = HashMap<String, Vec<(String, String)>>;

fn table_set(tables: &mut TableState, table: &str, col: &str, detail: String) {
    let cols = tables.entry(table.to_string()).or_default();
    if let Some((_, existing)) = cols.iter_mut().find(|(name, _)| name == col) {
        *existing = detail;
    } else {
        cols.push((col.to_string(), detail));
    }
}

fn table_get(tables: &TableState, table: &str, col: &str) -> Option<String> {
    tables
        .get(table)?
        .iter()
        .find(|(name, _)| name == col)
        .map(|(_, detail)| detail.clone())
}

fn table_remove_column(tables: &mut TableState, table: &str, col: &str) {
    if let Some(cols) = tables.get_mut(table) {
        cols.retain(|(name, _)| name != col);
    }
}

fn table_rename_column(tables: &mut TableState, table: &str, old: &str, new: &str) {
    let cols = tables.entry(table.to_string()).or_default();
    if let Some(entry) = cols.iter_mut().find(|(name, _)| name == old) {
        entry.0 = new.to_string();
    } else {
        cols.push((new.to_string(), String::new()));
    }
}

fn decode_sql_string(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix('\'') {
        if let Some(inner) = rest.strip_suffix('\'') {
            inner.replace("''", "'")
        } else {
            rest.replace("''", "'")
        }
    } else {
        raw.trim().trim_matches('\'').to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_ddl_node(
    ctx: &DdlCtx<'_>,
    line: u32,
    kind: NodeKind,
    lang: &str,
    name: String,
    shape: String,
    detail: String,
    out: &mut Vec<ContractNode>,
) {
    out.push(ContractNode::new(
        kind, lang, ctx.file, line, name, shape, detail,
    ));
}

fn emit_column(
    ctx: &DdlCtx<'_>,
    line: u32,
    table: &str,
    col: &str,
    shape: &str,
    detail: String,
    out: &mut Vec<ContractNode>,
) {
    emit_ddl_node(
        ctx,
        line,
        NodeKind::Column,
        "sql",
        format!("{table}.{col}"),
        shape.to_string(),
        detail,
        out,
    );
}

/// Parse CREATE TABLE / CREATE TYPE (and ALTER/DROP) statements in `text`
/// into contract nodes, replaying table/column state in source order.
pub fn extract_ddl(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    // Parse suppression directives before comments are stripped.
    let ignores = IgnoreLines::parse(text);
    let stripped = strip_sql_comments(text);
    let tokens = tokenize_sql(&stripped);
    let ctx = DdlCtx {
        file,
        stripped: &stripped,
        ignores: &ignores,
    };
    let mut tables: TableState = HashMap::new();
    let mut start = 0usize;
    for idx in 0..=tokens.len() {
        let at_end = idx == tokens.len();
        let is_sep = !at_end && is_punct_token(&stripped, &tokens[idx], ';');
        if !at_end && !is_sep {
            continue;
        }
        if start < idx {
            let stmt = &tokens[start..idx];
            parse_ddl_statement(&ctx, stmt, &mut tables, out);
        }
        start = idx + 1;
    }
}

fn parse_ddl_statement(
    ctx: &DdlCtx<'_>,
    tokens: &[Tok],
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    let Some(first) = tokens.first() else {
        return;
    };
    let Some(head) = tok_word_upper(ctx.stripped, first) else {
        return;
    };
    match head.as_str() {
        "CREATE" => parse_create(ctx, tokens, tables, out),
        "ALTER" => parse_alter(ctx, tokens, tables, out),
        "DROP" => parse_drop(ctx, tokens, tables, out),
        _ => {}
    }
}

fn parse_create(
    ctx: &DdlCtx<'_>,
    tokens: &[Tok],
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    let mut i = 1usize;
    if tok_at_is_word(ctx.stripped, tokens, i, "OR")
        && tok_at_is_word(ctx.stripped, tokens, i + 1, "REPLACE")
    {
        i += 2;
    }
    loop {
        let Some(tok) = tokens.get(i) else { return };
        let Some(word) = tok_word_upper(ctx.stripped, tok) else {
            break;
        };
        if matches!(
            word.as_str(),
            "TEMP" | "TEMPORARY" | "UNLOGGED" | "GLOBAL" | "LOCAL" | "TRANSIENT" | "VOLATILE"
        ) {
            i += 1;
        } else {
            break;
        }
    }
    let Some(head) = tokens.get(i) else { return };
    if tok_is_word(ctx.stripped, head, "TABLE") {
        i += 1;
        parse_create_table(ctx, tokens, i, tables, out);
    } else if tok_is_word(ctx.stripped, head, "TYPE") {
        let type_kw = head.clone();
        i += 1;
        parse_create_type(ctx, tokens, i, &type_kw, out);
    }
}

fn parse_create_table(
    ctx: &DdlCtx<'_>,
    tokens: &[Tok],
    mut i: usize,
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    let _ = consume_if_exists(ctx.stripped, tokens, &mut i);
    let Some(table) = parse_ident(ctx.stripped, tokens, &mut i) else {
        return;
    };
    // The column list must immediately follow the table name; `CREATE TABLE x
    // AS SELECT ...` / `CREATE TABLE x LIKE y` are not column-list DDL.
    let Some(open) = tokens
        .get(i)
        .filter(|tok| is_punct_token(ctx.stripped, tok, '('))
        .map(|_| i)
    else {
        return;
    };
    let close = find_matching_paren(ctx.stripped, tokens, open).unwrap_or(tokens.len());
    if open + 1 >= close {
        return;
    }
    let body = &tokens[open + 1..close];
    for (seg_start, seg_end) in split_top_level_ranges(ctx.stripped, body) {
        let segment = &body[seg_start..seg_end];
        let Some(first) = segment.first() else {
            continue;
        };
        if first.kind == TokKind::Word {
            if let Some(word) = tok_word_upper(ctx.stripped, first) {
                if CREATE_CONSTRAINT_KEYWORDS.contains(&word.to_ascii_lowercase().as_str()) {
                    continue;
                }
            }
        }
        if !matches!(first.kind, TokKind::Word | TokKind::QuotedIdent) {
            continue;
        }
        let col = unquote_sql_ident_token(ctx.stripped, first);
        if col.is_empty() {
            continue;
        }
        let detail = slice_tokens(ctx.stripped, &segment[1..]);
        let col_line = line_of(ctx.stripped, first.start);
        let end_offset = segment
            .last()
            .map(|tok| tok.end.saturating_sub(1))
            .unwrap_or(first.start);
        let end_line = line_of(ctx.stripped, end_offset);
        let ignored = (col_line..=end_line.max(col_line)).any(|line| ctx.ignores.is_ignored(line));
        table_set(tables, &table, &col, detail.clone());
        if !ignored {
            emit_column(ctx, col_line, &table, &col, "present", detail, out);
        }
    }
}

fn parse_create_type(
    ctx: &DdlCtx<'_>,
    tokens: &[Tok],
    mut i: usize,
    type_kw: &Tok,
    out: &mut Vec<ContractNode>,
) {
    let _ = consume_if_exists(ctx.stripped, tokens, &mut i);
    let Some(type_name) = parse_ident(ctx.stripped, tokens, &mut i) else {
        return;
    };
    let decl_line = line_of(ctx.stripped, type_kw.start);
    if tok_at_is_word(ctx.stripped, tokens, i, "AS") {
        i += 1;
    }
    if !tok_at_is_word(ctx.stripped, tokens, i, "ENUM") {
        return;
    }
    i += 1;
    let Some(open) = (i..tokens.len()).find(|idx| is_punct_token(ctx.stripped, &tokens[*idx], '('))
    else {
        return;
    };
    let close = find_matching_paren(ctx.stripped, tokens, open).unwrap_or(tokens.len());
    if open + 1 >= close {
        return;
    }
    let body = &tokens[open + 1..close];
    let mut values: Vec<(String, u32)> = Vec::new();
    for (seg_start, seg_end) in split_top_level_ranges(ctx.stripped, body) {
        let segment = &body[seg_start..seg_end];
        let Some(first) = segment.first() else {
            continue;
        };
        if first.kind != TokKind::Str {
            continue;
        }
        let raw = tok_text(ctx.stripped, first);
        let label = decode_sql_string(raw);
        if label.is_empty() {
            continue;
        }
        values.push((label, line_of(ctx.stripped, first.start)));
    }
    if values.is_empty() {
        return;
    }
    if ctx.ignores.is_ignored(decl_line) {
        return;
    }
    let joined = values
        .iter()
        .map(|(label, _)| label.as_str())
        .collect::<Vec<_>>()
        .join("|");
    emit_ddl_node(
        ctx,
        decl_line,
        NodeKind::JsonField,
        "sql",
        type_name.clone(),
        "enum".to_string(),
        joined,
        out,
    );
    for (label, line) in values {
        if ctx.ignores.is_ignored(line) {
            continue;
        }
        emit_ddl_node(
            ctx,
            line,
            NodeKind::JsonField,
            "sql",
            format!("{type_name}.{label}"),
            type_name.clone(),
            "enum_value".to_string(),
            out,
        );
    }
}

fn parse_alter(
    ctx: &DdlCtx<'_>,
    tokens: &[Tok],
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    let stmt_line = line_of(ctx.stripped, tokens[0].start);
    let mut i = 1usize;
    if !consume_word(ctx.stripped, tokens, &mut i, "TABLE") {
        return;
    }
    let _ = consume_if_exists(ctx.stripped, tokens, &mut i);
    if consume_word(ctx.stripped, tokens, &mut i, "ONLY") {
        // optional PostgreSQL ONLY modifier
    }
    let Some(table) = parse_ident(ctx.stripped, tokens, &mut i) else {
        return;
    };
    if i >= tokens.len() {
        return;
    }
    let actions = &tokens[i..];
    for (seg_start, seg_end) in split_top_level_ranges(ctx.stripped, actions) {
        let action = &actions[seg_start..seg_end];
        parse_alter_action(ctx, action, &table, stmt_line, tables, out);
    }
}

fn action_ignored(ctx: &DdlCtx<'_>, action: &[Tok], stmt_line: u32) -> bool {
    if ctx.ignores.is_ignored(stmt_line) {
        return true;
    }
    action
        .first()
        .map(|tok| ctx.ignores.is_ignored(line_of(ctx.stripped, tok.start)))
        .unwrap_or(false)
}

fn parse_alter_action(
    ctx: &DdlCtx<'_>,
    action: &[Tok],
    table: &str,
    stmt_line: u32,
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    let Some(head) = action.first() else {
        return;
    };
    let Some(word) = tok_word_upper(ctx.stripped, head) else {
        return;
    };
    let ignored = action_ignored(ctx, action, stmt_line);
    match word.as_str() {
        "ADD" => {
            let mut i = 1usize;
            let _ = consume_word(ctx.stripped, action, &mut i, "COLUMN");
            let _ = consume_if_exists(ctx.stripped, action, &mut i);
            let Some(tok) = action.get(i) else { return };
            if tok.kind == TokKind::Word {
                if let Some(w) = tok_word_upper(ctx.stripped, tok) {
                    if ALTER_CONSTRAINT_KEYWORDS.contains(&w.to_ascii_lowercase().as_str()) {
                        return;
                    }
                }
            }
            let Some(col) = parse_ident(ctx.stripped, action, &mut i) else {
                return;
            };
            let detail = slice_tokens(ctx.stripped, &action[i..]);
            table_set(tables, table, &col, detail.clone());
            if !ignored {
                emit_column(ctx, stmt_line, table, &col, "present", detail, out);
            }
        }
        "DROP" => {
            let mut i = 1usize;
            let _ = consume_word(ctx.stripped, action, &mut i, "COLUMN");
            let _ = consume_if_exists(ctx.stripped, action, &mut i);
            let Some(tok) = action.get(i) else { return };
            if tok.kind == TokKind::Word {
                if let Some(w) = tok_word_upper(ctx.stripped, tok) {
                    if ALTER_CONSTRAINT_KEYWORDS.contains(&w.to_ascii_lowercase().as_str()) {
                        return;
                    }
                }
            }
            let Some(col) = parse_ident(ctx.stripped, action, &mut i) else {
                return;
            };
            table_remove_column(tables, table, &col);
            if !ignored {
                emit_column(ctx, stmt_line, table, &col, "dropped", String::new(), out);
            }
        }
        "RENAME" => {
            let mut i = 1usize;
            if consume_word(ctx.stripped, action, &mut i, "COLUMN") {
                let Some(old) = parse_ident(ctx.stripped, action, &mut i) else {
                    return;
                };
                if !consume_word(ctx.stripped, action, &mut i, "TO") {
                    return;
                }
                let Some(new) = parse_ident(ctx.stripped, action, &mut i) else {
                    return;
                };
                rename_column(ctx, table, &old, &new, stmt_line, ignored, tables, out);
                return;
            }
            if tok_at_is_word(ctx.stripped, action, i, "TO")
                || tok_at_is_word(ctx.stripped, action, i, "AS")
            {
                i += 1;
                let Some(new_table) = parse_ident(ctx.stripped, action, &mut i) else {
                    return;
                };
                rename_table(ctx, table, &new_table, stmt_line, ignored, tables, out);
                return;
            }
            let Some(old) = parse_ident(ctx.stripped, action, &mut i) else {
                return;
            };
            if !consume_word(ctx.stripped, action, &mut i, "TO") {
                return;
            }
            let Some(new) = parse_ident(ctx.stripped, action, &mut i) else {
                return;
            };
            rename_column(ctx, table, &old, &new, stmt_line, ignored, tables, out);
        }
        "ALTER" => {
            let mut i = 1usize;
            let _ = consume_word(ctx.stripped, action, &mut i, "COLUMN");
            let Some(col) = parse_ident(ctx.stripped, action, &mut i) else {
                return;
            };
            let Some(sub) = action.get(i) else { return };
            if tok_is_word(ctx.stripped, sub, "TYPE") {
                i += 1;
                alter_column_type(ctx, action, i, table, &col, stmt_line, ignored, tables, out);
            } else if tok_is_word(ctx.stripped, sub, "SET") {
                i += 1;
                if tok_at_is_word(ctx.stripped, action, i, "DATA")
                    && tok_at_is_word(ctx.stripped, action, i + 1, "TYPE")
                {
                    i += 2;
                    alter_column_type(ctx, action, i, table, &col, stmt_line, ignored, tables, out);
                } else if tok_at_is_word(ctx.stripped, action, i, "NOT")
                    && tok_at_is_word(ctx.stripped, action, i + 1, "NULL")
                {
                    let prev = table_get(tables, table, &col).unwrap_or_default();
                    let detail = add_not_null(&prev);
                    table_set(tables, table, &col, detail.clone());
                    if !ignored {
                        emit_column(ctx, stmt_line, table, &col, "present", detail, out);
                    }
                }
            } else if tok_is_word(ctx.stripped, sub, "DROP")
                && tok_at_is_word(ctx.stripped, action, i + 1, "NOT")
                && tok_at_is_word(ctx.stripped, action, i + 2, "NULL")
            {
                let prev = table_get(tables, table, &col).unwrap_or_default();
                let detail = remove_not_null(&prev);
                table_set(tables, table, &col, detail.clone());
                if !ignored {
                    emit_column(ctx, stmt_line, table, &col, "present", detail, out);
                }
            }
        }
        "MODIFY" => {
            let mut i = 1usize;
            let _ = consume_word(ctx.stripped, action, &mut i, "COLUMN");
            let _ = consume_if_exists(ctx.stripped, action, &mut i);
            let Some(col) = parse_ident(ctx.stripped, action, &mut i) else {
                return;
            };
            let mut detail = slice_tokens(ctx.stripped, &action[i..]);
            if detail.is_empty() {
                detail = table_get(tables, table, &col).unwrap_or_default();
            }
            table_set(tables, table, &col, detail.clone());
            if !ignored {
                emit_column(ctx, stmt_line, table, &col, "present", detail, out);
            }
        }
        "CHANGE" => {
            let mut i = 1usize;
            let _ = consume_word(ctx.stripped, action, &mut i, "COLUMN");
            let Some(old) = parse_ident(ctx.stripped, action, &mut i) else {
                return;
            };
            let Some(new) = parse_ident(ctx.stripped, action, &mut i) else {
                return;
            };
            let detail = slice_tokens(ctx.stripped, &action[i..]);
            table_remove_column(tables, table, &old);
            table_set(tables, table, &new, detail.clone());
            if !ignored {
                emit_column(ctx, stmt_line, table, &old, "dropped", String::new(), out);
                emit_column(ctx, stmt_line, table, &new, "present", detail, out);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn alter_column_type(
    ctx: &DdlCtx<'_>,
    action: &[Tok],
    type_start: usize,
    table: &str,
    col: &str,
    stmt_line: u32,
    ignored: bool,
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    if type_start >= action.len() {
        return;
    }
    let mut depth = 0i32;
    let mut type_end = action.len();
    for (idx, tok) in action.iter().enumerate().skip(type_start) {
        if is_punct_token(ctx.stripped, tok, '(') {
            depth += 1;
        } else if is_punct_token(ctx.stripped, tok, ')') && depth > 0 {
            depth -= 1;
        } else if depth == 0 && tok_is_word(ctx.stripped, tok, "USING") {
            type_end = idx;
            break;
        }
    }
    let new_type = slice_tokens(ctx.stripped, &action[type_start..type_end]);
    if new_type.is_empty() {
        return;
    }
    let prev = table_get(tables, table, col).unwrap_or_default();
    let detail = if has_not_null(&prev) {
        add_not_null(&new_type)
    } else {
        new_type
    };
    table_set(tables, table, col, detail.clone());
    if !ignored {
        emit_column(ctx, stmt_line, table, col, "present", detail, out);
    }
}

#[allow(clippy::too_many_arguments)]
fn rename_column(
    ctx: &DdlCtx<'_>,
    table: &str,
    old: &str,
    new: &str,
    stmt_line: u32,
    ignored: bool,
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    let old_detail = table_get(tables, table, old).unwrap_or_default();
    table_rename_column(tables, table, old, new);
    if ignored {
        return;
    }
    emit_column(ctx, stmt_line, table, old, "dropped", String::new(), out);
    emit_column(ctx, stmt_line, table, new, "present", old_detail, out);
}

fn rename_table(
    ctx: &DdlCtx<'_>,
    old: &str,
    new: &str,
    stmt_line: u32,
    ignored: bool,
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    let old_cols = tables.remove(old);
    match old_cols {
        Some(cols) if !cols.is_empty() => {
            if !ignored {
                for (col, _) in &cols {
                    emit_column(ctx, stmt_line, old, col, "dropped", String::new(), out);
                }
                for (col, detail) in &cols {
                    emit_column(ctx, stmt_line, new, col, "present", detail.clone(), out);
                }
            }
            tables.insert(new.to_string(), cols);
        }
        _ => {
            if !ignored {
                // No column list was replayed for the old table (standalone
                // rename migration): emit table-level markers so the rename is
                // still observable without inventing column names.
                emit_ddl_node(
                    ctx,
                    stmt_line,
                    NodeKind::Column,
                    "sql",
                    old.to_string(),
                    "dropped".to_string(),
                    "table".to_string(),
                    out,
                );
                emit_ddl_node(
                    ctx,
                    stmt_line,
                    NodeKind::Column,
                    "sql",
                    new.to_string(),
                    "present".to_string(),
                    "table".to_string(),
                    out,
                );
            }
            tables.insert(new.to_string(), Vec::new());
        }
    }
}

fn parse_drop(
    ctx: &DdlCtx<'_>,
    tokens: &[Tok],
    tables: &mut TableState,
    out: &mut Vec<ContractNode>,
) {
    let stmt_line = line_of(ctx.stripped, tokens[0].start);
    let mut i = 1usize;
    if tok_at_is_word(ctx.stripped, tokens, i, "TEMPORARY")
        || tok_at_is_word(ctx.stripped, tokens, i, "TEMP")
    {
        i += 1;
    }
    if !consume_word(ctx.stripped, tokens, &mut i, "TABLE") {
        return;
    }
    let _ = consume_if_exists(ctx.stripped, tokens, &mut i);
    let mut names: Vec<String> = Vec::new();
    while i < tokens.len() {
        let tok = &tokens[i];
        if tok.kind == TokKind::Word {
            if let Some(word) = tok_word_upper(ctx.stripped, tok) {
                if matches!(word.as_str(), "CASCADE" | "RESTRICT" | "PURGE") {
                    break;
                }
            }
        }
        if is_punct_token(ctx.stripped, tok, ',') {
            i += 1;
            continue;
        }
        let Some(name) = parse_ident(ctx.stripped, tokens, &mut i) else {
            break;
        };
        names.push(name);
    }
    let ignored = ctx.ignores.is_ignored(stmt_line);
    for table in names {
        let removed = tables.remove(&table);
        if ignored {
            continue;
        }
        match removed {
            Some(cols) if !cols.is_empty() => {
                for (col, _) in cols {
                    emit_column(ctx, stmt_line, &table, &col, "dropped", String::new(), out);
                }
            }
            _ => {
                emit_ddl_node(
                    ctx,
                    stmt_line,
                    NodeKind::Column,
                    "sql",
                    table,
                    "dropped".to_string(),
                    "table".to_string(),
                    out,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// NOT NULL constraint helpers for ALTER COLUMN replay
// ---------------------------------------------------------------------------

fn has_not_null(detail: &str) -> bool {
    let tokens = tokenize_sql(detail);
    tokens
        .windows(2)
        .any(|pair| tok_is_word(detail, &pair[0], "NOT") && tok_is_word(detail, &pair[1], "NULL"))
}

fn add_not_null(detail: &str) -> String {
    let trimmed = detail.trim();
    if trimmed.is_empty() {
        return "NOT NULL".to_string();
    }
    if has_not_null(trimmed) {
        return trimmed.to_string();
    }
    format!("{trimmed} NOT NULL")
}

fn remove_not_null(detail: &str) -> String {
    let tokens = tokenize_sql(detail);
    if tokens.is_empty() {
        return detail.trim().to_string();
    }
    let mut out = String::new();
    let mut last = 0usize;
    let mut changed = false;
    let mut i = 0usize;
    while i < tokens.len() {
        if i + 1 < tokens.len()
            && tok_is_word(detail, &tokens[i], "NOT")
            && tok_is_word(detail, &tokens[i + 1], "NULL")
        {
            if let Some(before) = detail.get(last..tokens[i].start) {
                out.push_str(before);
            }
            last = tokens[i + 1].end;
            i += 2;
            changed = true;
            continue;
        }
        i += 1;
    }
    if !changed {
        return detail.trim().to_string();
    }
    if let Some(tail) = detail.get(last..) {
        out.push_str(tail);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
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
    let mut aliases: HashMap<String, String> = HashMap::new();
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

/// Split a comma list at paren depth 0, returning each trimmed segment.
fn split_top_level(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                let trimmed = s[start..i].trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let trimmed = s[start..].trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    out
}

fn unquote(s: &str) -> String {
    s.trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '[' || c == ']')
        .to_string()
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
