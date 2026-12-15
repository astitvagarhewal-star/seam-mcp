//! Rust extractor: Axum route macros (producers), Serde structs (JSON field
//! producers), `std::env::var` / `env!` reads (consumers), inline SQL strings.

use crate::extract::sql;
use crate::extract::util::{run_query, text_of};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{normalize_route_path, ContractNode, NodeKind};
use crate::lazy_re::{group, LazyRe};

const HTTP_METHODS: [&str; 8] = [
    "get", "post", "put", "delete", "patch", "head", "options", "trace",
];

static RE_STRING_IN_TOKENS: LazyRe = LazyRe::new(r#""([^"]*)""#);
static RE_RAW_STRING_IN_TOKENS: LazyRe = LazyRe::new(r##"r#+"(.*?)"#+"##);
static RE_SERDE_RENAME: LazyRe = LazyRe::new(r#"rename\s*=\s*"([^"]+)""#);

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
    out.push(ContractNode::new(
        NodeKind::Route,
        "rust",
        file,
        attr_item.start_position().row as u32 + 1,
        format!("{} /{}", name.to_uppercase(), segs.join("/")),
        name,
        path.to_string(),
    ));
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
            let mut method: Option<String> = None;
            let mut cursor = args.walk();
            for child in args.children(&mut cursor) {
                match child.kind() {
                    "string_literal" => {
                        if path.is_none() {
                            path = Some(strip_rust_string(&text_of(child, bytes)));
                            path_line = child.start_position().row as u32 + 1;
                        }
                    }
                    "call_expression" => {
                        if let Some(inner_fn) = child.child_by_field_name("function") {
                            let m = text_of(inner_fn, bytes).to_lowercase();
                            if HTTP_METHODS.contains(&m.as_str()) {
                                method = Some(m);
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(path), Some(method)) = (path, method) {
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
                    path,
                ));
            }
            return;
        }
    }

    // std::env::var("KEY") / env::var("KEY")
    let last_seg = ftext.rsplit("::").next().unwrap_or("");
    if last_seg == "var" || last_seg == "var_os" {
        if !ftext.contains("env") {
            return;
        }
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

/// Serde structs: one struct node + one JsonField producer per field
/// (wire name honors `#[serde(rename = "...")]`).
fn handle_struct(file: &str, text: &str, strukt: tree_sitter::Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    // in tree-sitter-rust, attributes are preceding siblings of the item, not children
    let mut has_serde = false;
    let mut sib = strukt.prev_sibling();
    while let Some(s) = sib {
        if s.kind() != "attribute_item" {
            break;
        }
        let t = text_of(s, bytes);
        if t.contains("Serialize") || t.contains("Deserialize") {
            has_serde = true;
        }
        sib = s.prev_sibling();
    }
    if !has_serde {
        return;
    }
    let Some(name_node) = strukt.child_by_field_name("name") else {
        return;
    };
    let sname = text_of(name_node, bytes);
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
        let mut sib = child.prev_sibling();
        while let Some(s) = sib {
            if s.kind() != "attribute_item" {
                break;
            }
            if let Some(cap) = RE_SERDE_RENAME.captures(&text_of(s, bytes)) {
                rename = Some(group(&cap, 1).to_string());
            }
            sib = s.prev_sibling();
        }
        if fname.is_empty() {
            continue;
        }
        let wire = rename.unwrap_or_else(|| fname.clone());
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
