//! Rust extractor: Axum route macros (producers), Serde structs (JSON field
//! producers), `std::env::var` / `env!` reads (consumers), inline SQL strings.

use crate::extract::sql;
use crate::extract::util::{run_query, text_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{identifier_words, normalize_route_path, to_snake_case, ContractNode, NodeKind};
use crate::lazy_re::{group, LazyRe};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

const HTTP_METHODS: [&str; 8] = [
    "get", "post", "put", "delete", "patch", "head", "options", "trace",
];

static RE_STRING_IN_TOKENS: LazyRe = LazyRe::new(r#""([^"]*)""#);
static RE_RAW_STRING_IN_TOKENS: LazyRe = LazyRe::new(r##"r#+"(.*?)"#+"##);
static RE_HTTP_METHOD_CALL: LazyRe =
    LazyRe::new(r"(?i)\b(get|post|put|delete|patch|head|options|trace)\s*\(");

/// Extractor for `.rs` files.
pub struct RustExtractor;

impl ContractExtractor for RustExtractor {
    fn lang(&self) -> Lang {
        Lang::Rust
    }

    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>) {
        extract(file, text, out)
    }
}

pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let language: tree_sitter::Language = tree_sitter_rust::LANGUAGE.into();
    let Some(tree) = crate::extract::util::parse(&language, text) else {
        return;
    };
    let root = tree.root_node();
    let bytes = text.as_bytes();
    let ignores = IgnoreLines::parse(text);

    run_query(&language, root, bytes, "(attribute_item) @a", |n| {
        handle_attr(file, text, n, out)
    });
    run_query(&language, root, bytes, "(call_expression) @c", |n| {
        handle_call(file, text, n, out)
    });
    run_query(&language, root, bytes, "(macro_invocation) @m", |n| {
        handle_macro(file, text, n, &ignores, out)
    });
    extract_structs(&language, root, bytes, file, &ignores, out);
    run_query(
        &language,
        root,
        bytes,
        "[(string_literal) (raw_string_literal)] @str",
        |n| {
            if let Ok(s) = n.utf8_text(bytes) {
                let inner = strip_rust_string(s);
                if sql::looks_like_sql(&inner) {
                    sql::push_sql_string_refs(
                        file,
                        "rust",
                        text,
                        n.start_position().row as u32 + 1,
                        &inner,
                        out,
                    );
                }
            }
        },
    );
}

fn strip_rust_string(s: &str) -> String {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix('r') {
        // raw string r"..." or r#"..."#
        let hashes = rest.chars().take_while(|c| *c == '#').count();
        let open = format!("r{}\"", "#".repeat(hashes));
        if let Some(inner) = rest.strip_prefix(&open[1..]) {
            let close = format!("\"{}", "#".repeat(hashes));
            return inner.strip_suffix(&close).unwrap_or(inner).to_string();
        }
    }
    t.trim_matches('"').to_string()
}

/// `#[get("/api/orders/{id}")]` and friends on handler fns.
fn handle_attr(file: &str, text: &str, attr_item: tree_sitter::Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    // attribute_item children: anonymous "#" token, then the `attribute` node
    let mut cur = attr_item.walk();
    let Some(attr) = attr_item
        .children(&mut cur)
        .find(|c| c.kind() == "attribute")
    else {
        return;
    };
    let mut acur = attr.walk();
    let name = attr
        .children(&mut acur)
        .find(|c| c.kind() == "identifier" || c.kind() == "scoped_identifier")
        .map(|n| text_of(n, bytes).to_lowercase())
        .unwrap_or_default();
    if !HTTP_METHODS.contains(&name.as_str()) {
        return;
    }
    let mut acur2 = attr.walk();
    let Some(tokens) = attr.children(&mut acur2).find(|c| c.kind() == "token_tree") else {
        return;
    };
    let tokens_text = text_of(tokens, bytes);
    let Some(cap) = RE_STRING_IN_TOKENS.captures(&tokens_text) else {
        return;
    };
    let path = group(&cap, 1);
    let segs = normalize_route_path(path);
    let route_name = format!("{} /{}", name.to_uppercase(), segs.join("/"));
    let line = attr_item.start_position().row as u32 + 1;
    out.push(ContractNode::new(
        NodeKind::Route,
        "rust",
        file,
        line,
        route_name.clone(),
        name,
        path.to_string(),
    ));

    // Find the handler function (next sibling that is a function_item) and extract return type
    if let Some(fn_item) = attr_item.next_sibling() {
        if fn_item.kind() == "function_item" {
            let line = attr_item.start_position().row as u32 + 1;
            extract_response_shape_from_fn(file, text, fn_item, &route_name, line, out);
        }
    }
}

/// Extract response shape fields from a handler function's return type.
/// Looks for return types like `axum::Json<OrderResponse>`, `Json<OrderResponse>`,
/// `impl IntoResponse`, or direct struct types.
fn extract_response_shape_from_fn(
    file: &str,
    text: &str,
    fn_item: tree_sitter::Node,
    route_name: &str,
    line: u32,
    out: &mut Vec<ContractNode>,
) {
    let bytes = text.as_bytes();
    // Get the return type of the function
    let Some(ret_type) = fn_item.child_by_field_name("return_type") else {
        return;
    };
    let ret_text = text_of(ret_type, bytes);

    // Try to extract the inner type from common response wrappers
    let inner_type = extract_inner_response_type(&ret_text);
    if inner_type.is_empty() {
        return;
    }

    // Find the struct definition for the inner type and emit ResponseShape nodes
    // For now, we emit a placeholder - the actual struct fields are already
    // emitted as JsonField nodes by handle_struct. We just need to link them
    // to the route via ResponseShape nodes.
    // The struct name is the inner_type (e.g., "OrderResponse")
    // We emit ResponseShape nodes with name like "GET /api/orders/*.fieldName"
    // but we need to know the fields. Since handle_struct runs separately,
    // we can't easily link them here without a second pass.
    // Instead, we'll emit a marker ResponseShape node for the route,
    // and the diff engine will match by route name prefix.
    // Actually, let's emit ResponseShape nodes for each field of the struct.
    // But we don't have the struct fields here...
    // Alternative: emit a single ResponseShape node with the struct name,
    // and in diff, match ResponseShape struct names to JsonField interface names.
    // For now, emit a marker that the route has a response shape.
    out.push(ContractNode::new(
        NodeKind::ResponseShape,
        "rust",
        file,
        line,
        format!("{}.{}", route_name, inner_type),
        "struct".to_string(),
        ret_text,
    ));
}

/// Extract the inner type from common response wrapper types.
/// e.g., "axum::Json<OrderResponse>" -> "OrderResponse"
///       "Json<OrderResponse>" -> "OrderResponse"
///       "impl IntoResponse" -> "" (can't determine statically)
///       "OrderResponse" -> "OrderResponse"
fn extract_inner_response_type(ret_text: &str) -> String {
    let t = ret_text.trim();
    // Handle axum::Json<T>, Json<T>, Result<T, E>, etc.
    if let Some(start) = t.find('<') {
        if let Some(end) = t.rfind('>') {
            let inner = &t[start + 1..end];
            // Handle nested generics like Result<Json<T>, E>
            if inner.contains('<') {
                return extract_inner_response_type(inner);
            }
            return inner.trim().to_string();
        }
    }
    // Direct type like "OrderResponse" or "Vec<OrderResponse>"
    if t.starts_with("Vec<") || t.starts_with("Option<") {
        return extract_inner_response_type(t);
    }
    // Plain type
    if t.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == ':')
    {
        return t.to_string();
    }
    String::new()
}

/// `.route("/path", get(handler))` chains and `std::env::var("KEY")` calls.
fn handle_call(file: &str, text: &str, call: tree_sitter::Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    let Some(fn_node) = call.child_by_field_name("function") else {
        return;
    };
    let Some(args) = call.child_by_field_name("arguments") else {
        return;
    };
    let ftext = text_of(fn_node, bytes);

    if fn_node.kind() == "field_expression" {
        let field = fn_node
            .child_by_field_name("field")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        if field == "route" {
            let mut path: Option<String> = None;
            let mut path_line = 0u32;
            let mut methods: Vec<String> = Vec::new();
            let mut cursor = args.walk();
            for child in args.children(&mut cursor) {
                match child.kind() {
                    "string_literal" => {
                        if path.is_none() {
                            path = Some(strip_rust_string(&text_of(child, bytes)));
                            path_line = child.start_position().row as u32 + 1;
                        }
                    }
                    "call_expression" => collect_http_methods(child, bytes, &mut methods),
                    _ => {}
                }
            }
            // Actix style: `web::resource("/x").route(web::get().to(h))` — the
            // path lives on the receiver, the method inside the route argument.
            if path.is_none() {
                if let Some(receiver) = fn_node.child_by_field_name("value") {
                    let recv_text = text_of(receiver, bytes);
                    path = RE_STRING_IN_TOKENS
                        .captures(&recv_text)
                        .map(|c| group(&c, 1).to_string());
                    path_line = receiver.start_position().row as u32 + 1;
                }
                let args_text = text_of(args, bytes);
                if let Some(cap) = RE_HTTP_METHOD_CALL.captures(&args_text) {
                    methods.push(group(&cap, 1).to_lowercase());
                }
            }
            if let Some(path) = path {
                for method in methods {
                    let segs = normalize_route_path(&path);
                    out.push(ContractNode::new(
                        NodeKind::Route,
                        "rust",
                        file,
                        if path_line > 0 {
                            path_line
                        } else {
                            call.start_position().row as u32 + 1
                        },
                        format!("{} /{}", method.to_uppercase(), segs.join("/")),
                        method,
                        path.clone(),
                    ));
                }
            }
            return;
        }
    }

    // std::env::var("KEY") / env::var("KEY")
    let mut segs = ftext.rsplit("::");
    let last_seg = segs.next().unwrap_or("");
    let parent_seg = segs.next().unwrap_or("");
    if (last_seg == "var" || last_seg == "var_os") && parent_seg == "env" {
        let mut cursor = args.walk();
        for child in args.children(&mut cursor) {
            if child.kind() == "string_literal" {
                let key = strip_rust_string(&text_of(child, bytes));
                if !key.is_empty() {
                    out.push(ContractNode::new(
                        NodeKind::EnvRead,
                        "rust",
                        file,
                        call.start_position().row as u32 + 1,
                        key,
                        "std::env::var".to_string(),
                        String::new(),
                    ));
                }
                return;
            }
        }
    }
}

/// `env!("KEY")` / `option_env!("KEY")` macros, and sqlx `query!` / `query_as!` /
/// `query_scalar!` / ... raw SQL strings (SqlRef consumers).
fn handle_macro(
    file: &str,
    text: &str,
    mac: tree_sitter::Node,
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
) {
    let bytes = text.as_bytes();
    let Some(name_node) = mac.child(0) else {
        return;
    };
    let name = text_of(name_node, bytes);
    let last_seg = name.rsplit("::").next().unwrap_or(name.as_str());
    let tokens = {
        let mut cursor = mac.walk();
        let found = mac.children(&mut cursor).find(|c| c.kind() == "token_tree");
        found
    };
    let Some(tokens) = tokens else { return };
    let tokens_text = text_of(tokens, bytes);

    if last_seg == "table" {
        let base_line = tokens.start_position().row as u32 + 1;
        extract_diesel_table(file, &tokens_text, base_line, ignores, out);
        return;
    }

    if last_seg == "env" || last_seg == "option_env" {
        if let Some(cap) = RE_STRING_IN_TOKENS.captures(&tokens_text) {
            out.push(ContractNode::new(
                NodeKind::EnvRead,
                "rust",
                file,
                mac.start_position().row as u32 + 1,
                group(&cap, 1).to_string(),
                "env!".to_string(),
                String::new(),
            ));
        }
        return;
    }

    if last_seg.starts_with("query") {
        let inner = RE_RAW_STRING_IN_TOKENS
            .captures(&tokens_text)
            .and_then(|c| c.get(1))
            .or_else(|| {
                RE_STRING_IN_TOKENS
                    .captures(&tokens_text)
                    .and_then(|c| c.get(1))
            })
            .map(|m| m.as_str());
        if let Some(inner) = inner {
            if sql::looks_like_sql(inner) {
                sql::push_sql_string_refs(
                    file,
                    "rust",
                    text,
                    mac.start_position().row as u32 + 1,
                    inner,
                    out,
                );
            }
        }
    }
}

/// Collect HTTP method names from an Axum method-router call such as
/// `get(list).post(create)` (nested `field_expression` receiver chain).
fn collect_http_methods(node: tree_sitter::Node, bytes: &[u8], out: &mut Vec<String>) {
    if node.kind() != "call_expression" {
        return;
    }
    let Some(f) = node.child_by_field_name("function") else {
        return;
    };
    let mut push_method = |m: String| {
        if HTTP_METHODS.contains(&m.as_str()) && !out.contains(&m) {
            out.push(m);
        }
    };
    match f.kind() {
        "identifier" => push_method(text_of(f, bytes).to_lowercase()),
        "scoped_identifier" => {
            let text = text_of(f, bytes);
            let last = text.rsplit("::").next().unwrap_or("");
            push_method(last.to_lowercase());
        }
        "field_expression" => {
            if let Some(field) = f.child_by_field_name("field") {
                push_method(text_of(field, bytes).to_lowercase());
            }
            if let Some(recv) = f.child_by_field_name("value") {
                collect_http_methods(recv, bytes, out);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Rust structs: Serde, Validator, SeaORM entities, and Diesel table! macros
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct SerdeAttrInfo {
    rename: Option<String>,
    rename_all: Option<String>,
    skip: bool,
    flatten: bool,
}

#[derive(Clone, Default)]
struct SeaOrmAttrInfo {
    table_name: Option<String>,
    column_name: Option<String>,
    nullable: Option<bool>,
    column_type: Option<String>,
    ignore: bool,
}

struct RustFieldDef {
    name: String,
    ty: String,
    line: u32,
    ignored: bool,
    serde: SerdeAttrInfo,
    sea: SeaOrmAttrInfo,
}

struct RustStructDef {
    raw_name: String,
    sname: String,
    line: u32,
    ignored: bool,
    is_serde: bool,
    is_sea_orm: bool,
    serde_container: SerdeAttrInfo,
    sea_container: SeaOrmAttrInfo,
    fields: Vec<RustFieldDef>,
}

/// Collect the `attribute_item` siblings that immediately precede `node`.
/// Comments between the attributes and the item are skipped so doc comments do
/// not hide `#[serde(...)]` / `#[sea_orm(...)]`. Returns `(raw_attr, line)` in
/// source order plus whether any attribute line was `seam-ignore`d.
fn preceding_attributes(
    node: Node,
    bytes: &[u8],
    ignores: &IgnoreLines,
) -> (Vec<(String, u32)>, bool) {
    let mut attrs = Vec::new();
    let mut any_ignored = false;
    let mut sib = node.prev_sibling();
    while let Some(s) = sib {
        match s.kind() {
            "attribute_item" => {
                let line = s.start_position().row as u32 + 1;
                if ignores.is_ignored(line) {
                    any_ignored = true;
                }
                attrs.push((text_of(s, bytes), line));
                sib = s.prev_sibling();
            }
            "line_comment" | "block_comment" => {
                sib = s.prev_sibling();
            }
            _ => break,
        }
    }
    attrs.reverse();
    (attrs, any_ignored)
}

/// Split `#[path(args)]` into its path and optional argument text.
fn attribute_parts(raw: &str) -> Option<(String, Option<String>)> {
    let s = raw.trim();
    let s = s
        .strip_prefix("#!")
        .or_else(|| s.strip_prefix('#'))?
        .trim_start();
    let inner = s.strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return None;
    }
    if let Some(open) = inner.find('(') {
        let path = inner[..open].trim();
        let rest = &inner[open + 1..];
        let args = matching_paren_content(rest)?;
        return Some((path.to_string(), Some(args.trim().to_string())));
    }
    if let Some((path, val)) = inner.split_once('=') {
        return Some((path.trim().to_string(), Some(val.trim().to_string())));
    }
    Some((inner.to_string(), None))
}

fn attr_path_name(path: &str) -> &str {
    let p = path.rsplit("::").next().unwrap_or(path);
    p.rsplit('.').next().unwrap_or(p).trim()
}

/// Find the matching close paren for a slice that starts just after the open
/// `(`. Quotes and nested delimiters are respected; never panics.
fn matching_paren_content(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                if depth == 0 {
                    return Some(&s[..i]);
                }
                depth -= 1;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Split a comma-separated attribute argument list at top level.
fn split_top_level_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let (idx, ch) = chars[i];
        if let Some(q) = quote {
            if ch == '\\' {
                i += 2;
                continue;
            }
            if ch == q {
                quote = None;
            }
        } else {
            match ch {
                '"' | '\'' => quote = Some(ch),
                '(' | '[' | '{' | '<' => depth += 1,
                ')' | ']' | '}' | '>' => {
                    if depth > 0 {
                        depth -= 1;
                    }
                }
                ',' if depth == 0 => {
                    let seg = s[start..idx].trim();
                    if !seg.is_empty() {
                        out.push(seg.to_string());
                    }
                    start = idx + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

enum AttrItem {
    Flag(String),
    Eq(String, String),
    Call(String, String),
}

fn parse_attr_item(raw: &str) -> Option<AttrItem> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut quote: Option<char> = None;
    let mut i = 0usize;
    while i < chars.len() {
        let (idx, ch) = chars[i];
        if let Some(q) = quote {
            if ch == '\\' {
                i += 2;
                continue;
            }
            if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => {
                let head = s[..idx].trim();
                let rest = &s[idx + 1..];
                let content = matching_paren_content(rest)?;
                return Some(AttrItem::Call(head.to_string(), content.to_string()));
            }
            '=' => {
                let key = s[..idx].trim();
                let val = s[idx + 1..].trim();
                return Some(AttrItem::Eq(key.to_string(), val.to_string()));
            }
            _ => {}
        }
        i += 1;
    }
    Some(AttrItem::Flag(s.to_string()))
}

fn unquote_attr_string(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.len() < 2 {
        return None;
    }
    let inner = if t.starts_with('"') && t.ends_with('"') {
        &t[1..t.len() - 1]
    } else {
        let rest = t.strip_prefix("r#\"")?;
        rest.strip_suffix("\"#")?
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn attr_bool_value(raw: &str) -> Option<bool> {
    match raw.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn parse_serde_attr(args: &str, info: &mut SerdeAttrInfo) {
    for item in split_top_level_args(args) {
        match parse_attr_item(&item) {
            Some(AttrItem::Flag(k)) => match k.as_str() {
                "skip" | "skip_serializing" | "skip_deserializing" => info.skip = true,
                "flatten" => info.flatten = true,
                _ => {}
            },
            Some(AttrItem::Eq(k, v)) => match k.as_str() {
                "rename" => {
                    if let Some(s) = unquote_attr_string(&v) {
                        info.rename = Some(s);
                    }
                }
                "rename_all" => {
                    if let Some(s) = unquote_attr_string(&v) {
                        info.rename_all = Some(s);
                    }
                }
                _ => {}
            },
            Some(AttrItem::Call(k, inner)) if k == "rename" || k == "rename_all" => {
                let mut serialized = None;
                let mut deserialized = None;
                for nested in split_top_level_args(&inner) {
                    if let Some(AttrItem::Eq(nk, nv)) = parse_attr_item(&nested) {
                        if nk == "serialize" {
                            serialized = unquote_attr_string(&nv);
                        } else if nk == "deserialize" {
                            deserialized = unquote_attr_string(&nv);
                        }
                    }
                }
                if let Some(s) = serialized.or(deserialized) {
                    if k == "rename" {
                        info.rename = Some(s);
                    } else {
                        info.rename_all = Some(s);
                    }
                }
            }
            _ => {}
        }
    }
}

fn parse_sea_attr(args: &str, info: &mut SeaOrmAttrInfo) {
    for item in split_top_level_args(args) {
        match parse_attr_item(&item) {
            Some(AttrItem::Flag(k)) => match k.as_str() {
                "nullable" => info.nullable = Some(true),
                "ignore" | "skip" => info.ignore = true,
                _ => {}
            },
            Some(AttrItem::Eq(k, v)) => match k.as_str() {
                "table_name" => {
                    if let Some(s) = unquote_attr_string(&v) {
                        info.table_name = Some(s);
                    }
                }
                "column_name" => {
                    if let Some(s) = unquote_attr_string(&v) {
                        info.column_name = Some(s);
                    }
                }
                "column_type" => {
                    if let Some(s) = unquote_attr_string(&v) {
                        info.column_type = Some(s);
                    }
                }
                "nullable" => {
                    if let Some(b) = attr_bool_value(&v) {
                        info.nullable = Some(b);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

fn derive_names(args: &str) -> Vec<String> {
    split_top_level_args(args)
        .into_iter()
        .filter_map(|item| {
            let t = item.trim();
            let head = t.split('<').next().unwrap_or(t).trim();
            let last = head.rsplit("::").next().unwrap_or(head).trim();
            if last.is_empty() {
                None
            } else {
                Some(last.to_string())
            }
        })
        .collect()
}

fn extract_structs(
    language: &tree_sitter::Language,
    root: Node,
    bytes: &[u8],
    file: &str,
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
) {
    let mut defs: Vec<RustStructDef> = Vec::new();
    run_query(language, root, bytes, "(struct_item) @s", |node| {
        let Some(name_node) = node.child_by_field_name("name") else {
            return;
        };
        let raw_name = text_of(name_node, bytes);
        if raw_name.is_empty() {
            return;
        }
        let line = node.start_position().row as u32 + 1;
        let (attrs, attr_ignored) = preceding_attributes(node, bytes, ignores);
        let mut is_serde = false;
        let mut is_sea_orm = false;
        let mut serde_container = SerdeAttrInfo::default();
        let mut sea_container = SeaOrmAttrInfo::default();
        for (raw, _) in &attrs {
            let Some((path, args)) = attribute_parts(raw) else {
                continue;
            };
            let pname = attr_path_name(&path);
            match pname {
                "derive" => {
                    if let Some(args) = args.as_deref() {
                        let names = derive_names(args);
                        if names
                            .iter()
                            .any(|n| matches!(n.as_str(), "Serialize" | "Deserialize" | "Validate"))
                        {
                            is_serde = true;
                        }
                        if names.iter().any(|n| n == "DeriveEntityModel") {
                            is_sea_orm = true;
                        }
                    }
                }
                "serde" => {
                    if let Some(args) = args.as_deref() {
                        parse_serde_attr(args, &mut serde_container);
                    }
                }
                "sea_orm" => {
                    if let Some(args) = args.as_deref() {
                        parse_sea_attr(args, &mut sea_container);
                    }
                }
                _ => {}
            }
        }
        let ignored = ignores.is_ignored(line) || attr_ignored || serde_container.skip;
        let sname = serde_container
            .rename
            .clone()
            .unwrap_or_else(|| raw_name.clone());
        let mut fields = Vec::new();
        if let Some(body) = node.child_by_field_name("body") {
            let mut cursor = body.walk();
            for child in body.children(&mut cursor) {
                if child.kind() != "field_declaration" {
                    continue;
                }
                let Some(fname_node) = child.child_by_field_name("name") else {
                    continue;
                };
                let fname = text_of(fname_node, bytes);
                if fname.is_empty() {
                    continue;
                }
                let fty = child
                    .child_by_field_name("type")
                    .map(|n| text_of(n, bytes))
                    .unwrap_or_default();
                let fline = child.start_position().row as u32 + 1;
                let fend = child.end_position().row as u32 + 1;
                let (fattrs, fattr_ignored) = preceding_attributes(child, bytes, ignores);
                let mut serde = SerdeAttrInfo::default();
                let mut sea = SeaOrmAttrInfo::default();
                for (raw, _) in &fattrs {
                    let Some((path, args)) = attribute_parts(raw) else {
                        continue;
                    };
                    match attr_path_name(&path) {
                        "serde" => {
                            if let Some(args) = args.as_deref() {
                                parse_serde_attr(args, &mut serde);
                            }
                        }
                        "sea_orm" => {
                            if let Some(args) = args.as_deref() {
                                parse_sea_attr(args, &mut sea);
                            }
                        }
                        // `#[validate(...)]` attributes never alter wire names/types,
                        // and are intentionally ignored here.
                        _ => {}
                    }
                }
                let field_ignored =
                    fattr_ignored || (fline..=fend.max(fline)).any(|l| ignores.is_ignored(l));
                fields.push(RustFieldDef {
                    name: fname,
                    ty: fty,
                    line: fline,
                    ignored: field_ignored,
                    serde,
                    sea,
                });
            }
        }
        defs.push(RustStructDef {
            raw_name,
            sname,
            line,
            ignored,
            is_serde,
            is_sea_orm,
            serde_container,
            sea_container,
            fields,
        });
    });

    let by_name: HashMap<String, usize> = defs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.raw_name.clone(), i))
        .collect();

    for (idx, def) in defs.iter().enumerate() {
        if def.ignored {
            continue;
        }
        if def.is_serde {
            emit_serde_struct(file, idx, def, &defs, &by_name, out);
        }
        if def.is_sea_orm {
            emit_sea_orm_struct(file, def, out);
        }
    }
}

fn apply_serde_rename_all(field: &str, style: &str) -> String {
    let words = identifier_words(field);
    if words.is_empty() {
        return field.to_string();
    }
    let capitalize = |w: &str| -> String {
        let mut c = w.chars();
        match c.next() {
            Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    };
    match style.trim() {
        "lowercase" => words.concat(),
        "UPPERCASE" => words.concat().to_uppercase(),
        "PascalCase" => words.iter().map(|w| capitalize(w)).collect(),
        "camelCase" => {
            let mut out = words[0].clone();
            for w in words.iter().skip(1) {
                out.push_str(&capitalize(w));
            }
            out
        }
        "snake_case" => words.join("_"),
        "SCREAMING_SNAKE_CASE" => words.join("_").to_uppercase(),
        "kebab-case" => words.join("-"),
        "SCREAMING-KEBAB-CASE" => words.join("-").to_uppercase(),
        _ => field.to_string(),
    }
}

fn serde_field_wire_name(field: &RustFieldDef, rename_all: Option<&str>) -> String {
    if let Some(rename) = &field.serde.rename {
        return rename.clone();
    }
    match rename_all {
        Some(style) => apply_serde_rename_all(&field.name, style),
        None => field.name.clone(),
    }
}

fn emit_serde_struct(
    file: &str,
    idx: usize,
    def: &RustStructDef,
    defs: &[RustStructDef],
    by_name: &HashMap<String, usize>,
    out: &mut Vec<ContractNode>,
) {
    let sname = def.sname.clone();
    out.push(ContractNode::new(
        NodeKind::JsonField,
        "rust",
        file,
        def.line,
        sname.clone(),
        "struct".to_string(),
        String::new(),
    ));

    let mut seen: HashSet<String> = HashSet::new();
    // Direct fields first so they shadow promoted flattened fields.
    for field in &def.fields {
        if field.ignored || field.serde.skip || field.serde.flatten {
            continue;
        }
        let wire = serde_field_wire_name(field, def.serde_container.rename_all.as_deref());
        if seen.insert(wire.clone()) {
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "rust",
                file,
                field.line,
                format!("{sname}.{wire}"),
                sname.clone(),
                field.ty.clone(),
            ));
        }
    }

    let mut visited: HashSet<usize> = HashSet::new();
    visited.insert(idx);
    for field in &def.fields {
        if field.ignored || field.serde.skip || !field.serde.flatten {
            continue;
        }
        let Some(target) = resolve_local_struct_type(&field.ty, by_name) else {
            continue;
        };
        let mut promoted: Vec<(String, String, u32)> = Vec::new();
        expand_flattened_serde(target, defs, by_name, &mut visited, &mut promoted, 0);
        visited.remove(&target);
        for (wire, detail, line) in promoted {
            if seen.insert(wire.clone()) {
                out.push(ContractNode::new(
                    NodeKind::JsonField,
                    "rust",
                    file,
                    line,
                    format!("{sname}.{wire}"),
                    sname.clone(),
                    detail,
                ));
            }
        }
    }
}

fn expand_flattened_serde(
    idx: usize,
    defs: &[RustStructDef],
    by_name: &HashMap<String, usize>,
    visited: &mut HashSet<usize>,
    out: &mut Vec<(String, String, u32)>,
    depth: usize,
) {
    if depth > 8 || !visited.insert(idx) {
        return;
    }
    let def = &defs[idx];
    for field in &def.fields {
        if field.ignored || field.serde.skip || field.serde.flatten {
            continue;
        }
        let wire = serde_field_wire_name(field, def.serde_container.rename_all.as_deref());
        if !out.iter().any(|(w, _, _)| w == &wire) {
            out.push((wire, field.ty.clone(), field.line));
        }
    }
    for field in &def.fields {
        if field.ignored || field.serde.skip || !field.serde.flatten {
            continue;
        }
        let Some(target) = resolve_local_struct_type(&field.ty, by_name) else {
            continue;
        };
        let mut promoted = Vec::new();
        expand_flattened_serde(target, defs, by_name, visited, &mut promoted, depth + 1);
        for (wire, detail, line) in promoted {
            if !out.iter().any(|(w, _, _)| w == &wire) {
                out.push((wire, detail, line));
            }
        }
    }
    visited.remove(&idx);
}

fn resolve_local_struct_type(ty: &str, by_name: &HashMap<String, usize>) -> Option<usize> {
    let mut t = ty.trim();
    t = t.trim_start_matches('&').trim();
    loop {
        let unwrapped = ["Option<", "Box<", "Arc<", "Rc<"]
            .iter()
            .find_map(|prefix| {
                t.strip_prefix(prefix)
                    .and_then(|x| x.strip_suffix('>'))
                    .map(str::trim)
            });
        match unwrapped {
            Some(inner) => t = inner,
            None => break,
        }
    }
    let head = t.split('<').next().unwrap_or(t).trim();
    let last = head.rsplit("::").next().unwrap_or(head).trim();
    let last = last.rsplit('.').next().unwrap_or(last).trim();
    by_name.get(last).copied()
}

fn emit_sea_orm_struct(file: &str, def: &RustStructDef, out: &mut Vec<ContractNode>) {
    let table = def
        .sea_container
        .table_name
        .clone()
        .unwrap_or_else(|| to_snake_case(&def.raw_name))
        .to_lowercase();
    if table.is_empty() {
        return;
    }
    for field in &def.fields {
        if field.ignored || field.sea.ignore {
            continue;
        }
        let col = field
            .sea
            .column_name
            .clone()
            .unwrap_or_else(|| field.name.clone())
            .to_lowercase();
        if col.is_empty() {
            continue;
        }
        let (base, type_nullable) =
            normalize_sea_orm_type(&field.ty, field.sea.column_type.as_deref());
        let nullable = field.sea.nullable.unwrap_or(type_nullable);
        let detail = if nullable && base != "null" && !base.ends_with(" | null") {
            format!("{base} | null")
        } else {
            base
        };
        out.push(ContractNode::new(
            NodeKind::Column,
            "rust",
            file,
            field.line,
            format!("{table}.{col}"),
            "present".to_string(),
            detail,
        ));
    }
}

fn clean_sea_orm_type(raw: &str) -> String {
    let mut t = raw.trim().to_string();
    loop {
        let before = t.clone();
        if let Some(rest) = t.strip_prefix('&') {
            t = rest.trim().to_string();
        }
        if let Some(rest) = t.strip_prefix("mut ") {
            t = rest.trim().to_string();
        }
        if t.starts_with('\'') {
            if let Some(pos) = t.find(char::is_whitespace) {
                t = t[pos..].trim().to_string();
            }
        }
        if t == before {
            break;
        }
    }
    t.trim().trim_end_matches(',').trim().to_string()
}

fn unwrap_any_generic<'a>(s: &'a str, names: &[&str]) -> Option<&'a str> {
    let open = s.find('<')?;
    if !s.ends_with('>') {
        return None;
    }
    let head = s[..open].trim();
    let last = head.rsplit("::").next().unwrap_or(head).trim();
    if names
        .iter()
        .any(|n| last == *n || last.eq_ignore_ascii_case(n))
    {
        Some(s[open + 1..s.len() - 1].trim())
    } else {
        None
    }
}

fn normalize_sea_orm_type(raw: &str, column_type: Option<&str>) -> (String, bool) {
    let mut t = clean_sea_orm_type(raw);
    let mut nullable = false;
    loop {
        if let Some(inner) = unwrap_any_generic(
            &t,
            &["Option", "std::option::Option", "core::option::Option"],
        ) {
            nullable = true;
            t = clean_sea_orm_type(inner);
            continue;
        }
        if let Some(inner) = unwrap_any_generic(&t, &["Box", "Arc", "Rc"]) {
            t = clean_sea_orm_type(inner);
            continue;
        }
        break;
    }
    for wrapper in ["Vec", "VecDeque", "HashSet", "BTreeSet", "LinkedList"] {
        if unwrap_any_generic(&t, &[wrapper]).is_some() {
            return ("unknown[]".to_string(), nullable);
        }
    }
    if t.starts_with('[') && t.ends_with(']') {
        return ("unknown[]".to_string(), nullable);
    }
    for wrapper in ["HashMap", "BTreeMap"] {
        if unwrap_any_generic(&t, &[wrapper]).is_some() {
            return ("object".to_string(), nullable);
        }
    }
    let head = t.split('<').next().unwrap_or(t.as_str()).trim();
    let last = head.rsplit("::").next().unwrap_or(head).trim();
    let last = last.rsplit('.').next().unwrap_or(last).trim();
    let base = match last {
        "String"
        | "str"
        | "char"
        | "Uuid"
        | "DateTime"
        | "DateTimeWithTimeZone"
        | "NaiveDateTime"
        | "NaiveDate"
        | "NaiveTime"
        | "Date"
        | "Time"
        | "Timestamp"
        | "TimestampWithTimeZone" => "string".to_string(),
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" | "f32" | "f64" | "Decimal" | "BigDecimal" | "Float" | "Int" | "BigInt" => {
            "number".to_string()
        }
        "bool" => "boolean".to_string(),
        "Json" | "JsonValue" | "Value" | "Map" | "Object" => "object".to_string(),
        _ => {
            if let Some(ct) = column_type {
                sea_orm_column_type(ct).to_string()
            } else if last.is_empty() {
                "unknown".to_string()
            } else {
                last.to_string()
            }
        }
    };
    (base, nullable)
}

fn sea_orm_column_type(ct: &str) -> &'static str {
    let head = ct.trim().split('<').next().unwrap_or(ct).trim();
    let last = head.rsplit("::").next().unwrap_or(head).trim();
    match last.to_ascii_lowercase().as_str() {
        "text" | "string" | "char" | "uuid" | "timestamp" | "timestamptz" | "date" | "time"
        | "binary" | "blob" | "varchar" => "string",
        "integer" | "int" | "bigint" | "smallint" | "tinyinteger" | "decimal" | "float"
        | "double" => "number",
        "boolean" | "bool" => "boolean",
        "json" | "jsonb" => "object",
        _ => "unknown",
    }
}

// ---------------------------------------------------------------------------
// Diesel `table! { ... }` schemas
// ---------------------------------------------------------------------------

/// Strip Rust line/block comments by replacing comment bytes with spaces while
/// preserving newlines and byte offsets, so line numbers computed from the
/// cleaned text still match the source file. String literals are preserved.
fn strip_rust_comments_preserve_offsets(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut buf = bytes.to_vec();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                let c = bytes[i];
                if c == b'\\' {
                    i += 2;
                    continue;
                }
                i += 1;
                if c == b'"' {
                    break;
                }
            }
            continue;
        }
        if b == b'r' {
            let mut j = i + 1;
            while bytes.get(j) == Some(&b'#') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'"') {
                let hashes = j - (i + 1);
                j += 1;
                while j < bytes.len() {
                    if bytes[j] == b'"' {
                        let mut k = j + 1;
                        let mut matched = 0usize;
                        while matched < hashes && bytes.get(k) == Some(&b'#') {
                            matched += 1;
                            k += 1;
                        }
                        if matched == hashes {
                            j = k;
                            break;
                        }
                    }
                    j += 1;
                }
                i = j;
                continue;
            }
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
    String::from_utf8(buf).unwrap_or_default()
}

fn find_matching_delim(s: &str, open: usize, open_b: u8, close_b: u8) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open) != Some(&open_b) {
        return None;
    }
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            quote = Some(b);
        } else if b == open_b {
            depth += 1;
        } else if b == close_b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn collect_diesel_attrs(
    cleaned: &str,
    pos: &mut usize,
    end: usize,
    base_line: u32,
) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    loop {
        while *pos < end {
            let c = cleaned[*pos..end].chars().next().unwrap_or(' ');
            if c.is_whitespace() {
                *pos += c.len_utf8();
            } else {
                break;
            }
        }
        if *pos >= end || !cleaned[*pos..end].starts_with("#[") {
            break;
        }
        let open = *pos + 1;
        let Some(close) = find_matching_delim(cleaned, open, b'[', b']') else {
            break;
        };
        if close >= end {
            break;
        }
        let line = base_line + cleaned[..*pos].matches('\n').count() as u32;
        out.push((cleaned[open + 1..close].to_string(), line));
        *pos = close + 1;
    }
    out
}

fn diesel_attr_sql_name(attrs: &[(String, u32)]) -> Option<String> {
    for (raw, _) in attrs {
        if let Some(AttrItem::Eq(k, v)) = parse_attr_item(raw) {
            if k == "sql_name" {
                if let Some(s) = unquote_attr_string(&v) {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn extract_diesel_table(
    file: &str,
    tokens_text: &str,
    base_line: u32,
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
) {
    let cleaned = strip_rust_comments_preserve_offsets(tokens_text);
    let Some(first_open) = cleaned.find('{') else {
        return;
    };
    let Some(first_close) = find_matching_delim(&cleaned, first_open, b'{', b'}') else {
        return;
    };
    let content_start = first_open + 1;
    let content_end = first_close.min(cleaned.len());
    let mut pos = content_start;
    while pos < content_end {
        // Skip whitespace and statement punctuation between tables.
        while pos < content_end {
            let c = cleaned[pos..content_end].chars().next().unwrap_or(' ');
            if c.is_whitespace() || c == ',' || c == ';' {
                pos += c.len_utf8();
            } else {
                break;
            }
        }
        if pos >= content_end {
            break;
        }
        let attrs = collect_diesel_attrs(&cleaned, &mut pos, content_end, base_line);
        if pos >= content_end {
            break;
        }
        let header_start = pos;
        let bytes = cleaned.as_bytes();
        let mut cursor = pos;
        while cursor < content_end && bytes[cursor] != b'{' && bytes[cursor] != b'(' {
            cursor += 1;
        }
        if cursor >= content_end {
            break;
        }
        let header = cleaned[header_start..cursor].trim();
        if bytes[cursor] == b'(' {
            let Some(pk_close) = find_matching_delim(&cleaned, cursor, b'(', b')') else {
                break;
            };
            cursor = pk_close + 1;
            while cursor < content_end && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
        }
        if cursor >= content_end || bytes[cursor] != b'{' {
            break;
        }
        let open_brace = cursor;
        let Some(close_brace) = find_matching_delim(&cleaned, open_brace, b'{', b'}') else {
            break;
        };
        if close_brace > content_end {
            break;
        }
        let table_line = base_line + cleaned[..header_start].matches('\n').count() as u32;
        let table_ignored =
            ignores.is_ignored(table_line) || attrs.iter().any(|(_, l)| ignores.is_ignored(*l));
        if !table_ignored {
            let raw_table = diesel_attr_sql_name(&attrs).unwrap_or_else(|| {
                header
                    .rsplit_once("::")
                    .map(|(_, t)| t.trim())
                    .unwrap_or(header)
                    .rsplit_once('.')
                    .map(|(_, t)| t.trim())
                    .unwrap_or(header)
                    .to_string()
            });
            let table = raw_table
                .trim()
                .trim_matches(|c| c == '"' || c == '`')
                .trim_start_matches("r#")
                .to_lowercase();
            if !table.is_empty() {
                for (col, detail, line) in
                    parse_diesel_columns(&cleaned, open_brace + 1, close_brace, base_line, ignores)
                {
                    out.push(ContractNode::new(
                        NodeKind::Column,
                        "rust",
                        file,
                        line,
                        format!("{table}.{col}"),
                        "present".to_string(),
                        detail,
                    ));
                }
            }
        }
        pos = close_brace + 1;
    }
}

fn parse_diesel_columns(
    cleaned: &str,
    start: usize,
    end: usize,
    base_line: u32,
    ignores: &IgnoreLines,
) -> Vec<(String, String, u32)> {
    let bytes = cleaned.as_bytes();
    let mut segments = Vec::new();
    let mut seg_start = start;
    let mut paren = 0i32;
    let mut angle = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = start;
    while i < end {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => quote = Some(b),
            b'(' => paren += 1,
            b')' => {
                if paren > 0 {
                    paren -= 1;
                }
            }
            b'[' => bracket += 1,
            b']' => {
                if bracket > 0 {
                    bracket -= 1;
                }
            }
            b'{' => brace += 1,
            b'}' => {
                if brace > 0 {
                    brace -= 1;
                }
            }
            b'<' => angle += 1,
            b'>' => {
                if angle > 0 {
                    angle -= 1;
                }
            }
            b',' if paren == 0 && angle == 0 && bracket == 0 && brace == 0 => {
                segments.push((seg_start, i));
                seg_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if seg_start < end {
        segments.push((seg_start, end));
    }

    let mut out = Vec::new();
    for (seg_start, seg_end) in segments {
        let mut p = seg_start;
        let attrs = collect_diesel_attrs(cleaned, &mut p, seg_end, base_line);
        while p < seg_end {
            let c = cleaned[p..seg_end].chars().next().unwrap_or(' ');
            if c.is_whitespace() {
                p += c.len_utf8();
            } else {
                break;
            }
        }
        if p >= seg_end {
            continue;
        }
        let body = &cleaned[p..seg_end];
        let Some(arrow) = find_diesel_arrow(body) else {
            continue;
        };
        let raw_col = body[..arrow].trim();
        let raw_ty = body[arrow + 2..].trim().trim_end_matches(',').trim();
        if raw_col.is_empty() || raw_ty.is_empty() {
            continue;
        }
        let line = base_line + cleaned[..p].matches('\n').count() as u32;
        if ignores.is_ignored(line) || attrs.iter().any(|(_, l)| ignores.is_ignored(*l)) {
            continue;
        }
        let col = diesel_attr_sql_name(&attrs)
            .unwrap_or_else(|| raw_col.to_string())
            .trim()
            .trim_matches(|c| c == '"' || c == '`')
            .trim_start_matches("r#")
            .to_lowercase();
        if col.is_empty() {
            continue;
        }
        out.push((col, normalize_diesel_type(raw_ty), line));
    }
    out
}

fn find_diesel_arrow(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut paren = 0i32;
    let mut angle = 0i32;
    let mut bracket = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => quote = Some(b),
            b'(' => paren += 1,
            b')' => {
                if paren > 0 {
                    paren -= 1;
                }
            }
            b'[' => bracket += 1,
            b']' => {
                if bracket > 0 {
                    bracket -= 1;
                }
            }
            b'<' => angle += 1,
            b'>' => {
                if angle > 0 {
                    angle -= 1;
                }
            }
            b'-' if bytes[i + 1] == b'>' && paren == 0 && angle == 0 && bracket == 0 => {
                return Some(i);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn unwrap_typed_generic<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let open = s.find('<')?;
    if !s.ends_with('>') {
        return None;
    }
    let head = s[..open].trim();
    let last = head.rsplit("::").next().unwrap_or(head).trim();
    let last = last.rsplit('.').next().unwrap_or(last).trim();
    if last.eq_ignore_ascii_case(name) {
        Some(s[open + 1..s.len() - 1].trim())
    } else {
        None
    }
}

fn normalize_diesel_type(raw: &str) -> String {
    let t = raw.trim().trim_end_matches(',').trim();
    if let Some(inner) = unwrap_typed_generic(t, "Nullable") {
        let base = normalize_diesel_type(inner);
        if base == "null" || base.ends_with(" | null") {
            return base;
        }
        return format!("{base} | null");
    }
    if let Some(inner) = unwrap_typed_generic(t, "Option") {
        let base = normalize_diesel_type(inner);
        if base == "null" || base.ends_with(" | null") {
            return base;
        }
        return format!("{base} | null");
    }
    for wrapper in ["Array", "Vec"] {
        if unwrap_typed_generic(t, wrapper).is_some() {
            return "unknown[]".to_string();
        }
    }
    if let Some(inner) = unwrap_typed_generic(t, "Unsigned") {
        return normalize_diesel_type(inner);
    }
    let head = t.split('<').next().unwrap_or(t).trim();
    let last = head.rsplit("::").next().unwrap_or(head).trim();
    let last = last.rsplit('.').next().unwrap_or(last).trim();
    match last.to_ascii_lowercase().as_str() {
        "text" | "varchar" | "char" | "bpchar" | "citext" | "name" | "uuid" | "timestamp"
        | "timestamptz" | "date" | "time" | "interval" | "inet" | "cidr" | "macaddr" | "bytea"
        | "binary" | "blob" => "string".to_string(),
        "int2" | "int4" | "int8" | "smallint" | "integer" | "int" | "bigint" | "tinyint"
        | "float4" | "float8" | "double" | "doubleprecision" | "real" | "numeric" | "decimal"
        | "money" | "serial" | "bigserial" | "smallserial" => "number".to_string(),
        "bool" | "boolean" => "boolean".to_string(),
        "json" | "jsonb" => "object".to_string(),
        _ => "unknown".to_string(),
    }
}
