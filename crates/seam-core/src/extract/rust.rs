//! Rust extractor: Axum route macros (producers), Serde structs (JSON field
//! producers), `std::env::var` / `env!` reads (consumers), inline SQL strings.

use crate::extract::sql;
use crate::extract::util::{run_query, text_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{apply_rename_all, normalize_route_path, ContractNode, NodeKind};
use crate::lazy_re::{group, LazyRe};

const HTTP_METHODS: [&str; 8] = [
    "get", "post", "put", "delete", "patch", "head", "options", "trace",
];

static RE_STRING_IN_TOKENS: LazyRe = LazyRe::new(r#""([^"]*)""#);
static RE_RAW_STRING_IN_TOKENS: LazyRe = LazyRe::new(r##"r#+"(.*?)"#+"##);
static RE_SERDE_RENAME: LazyRe = LazyRe::new(r#"rename\s*=\s*"([^"]+)""#);
static RE_SERDE_RENAME_ALL: LazyRe = LazyRe::new(r#"rename_all\s*=\s*"([^"]+)""#);
static RE_SERDE_SKIP: LazyRe = LazyRe::new(r"\bskip\b");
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

    run_query(&language, root, bytes, "(attribute_item) @a", |n| {
        handle_attr(file, text, n, out)
    });
    run_query(&language, root, bytes, "(call_expression) @c", |n| {
        handle_call(file, text, n, out)
    });
    run_query(&language, root, bytes, "(macro_invocation) @m", |n| {
        handle_macro(file, text, n, out)
    });
    run_query(&language, root, bytes, "(struct_item) @s", |n| {
        handle_struct(file, text, n, out)
    });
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
fn handle_macro(file: &str, text: &str, mac: tree_sitter::Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    let Some(name_node) = mac.child(0) else {
        return;
    };
    let name = text_of(name_node, bytes);
    let last_seg = name.rsplit("::").next().unwrap_or(name.as_str());
    let Some(tokens) = mac.child(1) else { return };
    let tokens_text = text_of(tokens, bytes);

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

/// Serde structs: one struct node + one JsonField producer per field
/// (wire name honors `#[serde(rename = "...")]` and container
/// `#[serde(rename_all = "...")]`; `#[serde(skip)]` fields are omitted).
fn handle_struct(file: &str, text: &str, strukt: tree_sitter::Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    let ignores = IgnoreLines::parse(text);
    // in tree-sitter-rust, attributes are preceding siblings of the item, not children
    let mut has_serde = false;
    let mut rename_all: Option<String> = None;
    let mut struct_rename: Option<String> = None;
    let mut sib = strukt.prev_sibling();
    while let Some(s) = sib {
        if s.kind() != "attribute_item" {
            break;
        }
        let t = text_of(s, bytes);
        if t.contains("Serialize") || t.contains("Deserialize") {
            has_serde = true;
        }
        if let Some(cap) = RE_SERDE_RENAME_ALL.captures(&t) {
            rename_all = Some(group(&cap, 1).to_string());
        }
        if let Some(cap) = RE_SERDE_RENAME.captures(&t) {
            struct_rename = Some(group(&cap, 1).to_string());
        }
        sib = s.prev_sibling();
    }
    if !has_serde {
        return;
    }
    let Some(name_node) = strukt.child_by_field_name("name") else {
        return;
    };
    let raw_name = text_of(name_node, bytes);
    let sname = struct_rename.unwrap_or(raw_name);
    let line = strukt.start_position().row as u32 + 1;
    out.push(ContractNode::new(
        NodeKind::JsonField,
        "rust",
        file,
        line,
        sname.clone(),
        "struct".to_string(),
        String::new(),
    ));
    let Some(body) = strukt.child_by_field_name("body") else {
        return;
    };
    let mut cursor = body.walk();
    for child in body.children(&mut cursor) {
        if child.kind() != "field_declaration" {
            continue;
        }
        let fname = child
            .child_by_field_name("name")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        let fty = child
            .child_by_field_name("type")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        // field attributes are preceding siblings of the field_declaration
        let mut rename: Option<String> = None;
        let field_start = child.start_position().row as u32 + 1;
        let field_end = child.end_position().row as u32 + 1;
        let mut skip = ignores.is_ignored(field_start) || ignores.is_ignored(field_end);
        let mut sib = child.prev_sibling();
        while let Some(s) = sib {
            if s.kind() != "attribute_item" {
                break;
            }
            let attr = text_of(s, bytes);
            if RE_SERDE_SKIP.is_match(&attr)
                || ignores.is_ignored(s.start_position().row as u32 + 1)
            {
                skip = true;
            }
            if let Some(cap) = RE_SERDE_RENAME.captures(&attr) {
                rename = Some(group(&cap, 1).to_string());
            }
            sib = s.prev_sibling();
        }
        if fname.is_empty() || skip {
            continue;
        }
        let wire = rename.unwrap_or_else(|| match &rename_all {
            Some(style) => apply_rename_all(&fname, style),
            None => fname.clone(),
        });
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "rust",
            file,
            child.start_position().row as u32 + 1,
            format!("{sname}.{wire}"),
            sname.clone(),
            fty,
        ));
    }
}
