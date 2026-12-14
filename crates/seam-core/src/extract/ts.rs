//! TypeScript/JavaScript extractor: fetch/axios call consumers, TS interfaces
//! (JSON field consumers), `process.env.*` reads, and inline SQL strings.

use crate::extract::sql;
use crate::index::Lang;
use crate::ir::{normalize_route_path, ContractNode, NodeKind};
use regex::Regex;
use std::sync::LazyLock;
use tree_sitter::{Node, Parser, Query, QueryCursor};

static RE_TEMPLATE_SUB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{[^}]*\}").unwrap());

pub fn extract(file: &str, text: &str, lang: Lang, out: &mut Vec<ContractNode>) {
    let language: tree_sitter::Language = match lang {
        Lang::Ts if file.ends_with(".tsx") || file.ends_with(".jsx") => {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        }
        Lang::Ts => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        _ => tree_sitter_javascript::LANGUAGE.into(),
    };
    let mut parser = Parser::new();
    if parser.set_language(&language).is_err() {
        return;
    }
    let Some(tree) = parser.parse(text, None) else { return };
    let root = tree.root_node();
    let bytes = text.as_bytes();
    let lang_str = lang.as_str();

    run_query(&language, root, bytes, "(call_expression) @c", |n| {
        handle_call(file, text, lang_str, n, out)
    });
    run_query(&language, root, bytes, "(interface_declaration) @i", |n| {
        handle_object_type(file, lang_str, text, n.child_by_field_name("name"), n.child_by_field_name("body"), "interface", out)
    });
    run_query(&language, root, bytes, "(type_alias_declaration) @t", |n| {
        handle_object_type(file, lang_str, text, n.child_by_field_name("name"), n.child_by_field_name("value"), "type", out)
    });
    run_query(&language, root, bytes, "(member_expression) @m", |n| handle_member(file, lang_str, text, n, out));
    run_query(&language, root, bytes, "(subscript_expression) @s", |n| handle_subscript(file, lang_str, text, n, out));
    run_query(&language, root, bytes, "[(string) (template_string)] @str", |n| {
        if let Ok(s) = n.utf8_text(bytes) {
            let inner = s.trim_matches('"').trim_matches('\'').trim_matches('`');
            if sql::looks_like_sql(inner) {
                sql::push_sql_string_refs(file, lang_str, text, n.start_position().row as u32 + 1, inner, out);
            }
        }
    });
}

fn run_query(language: &tree_sitter::Language, root: Node, bytes: &[u8], src: &str, mut f: impl FnMut(Node)) {
    use streaming_iterator::StreamingIteratorMut;
    let Ok(q) = Query::new(language, src) else { return };
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&q, root, bytes);
    while let Some(m) = matches.next_mut() {
        for cap in m.captures() {
            f(cap.node);
        }
    }
}

fn text_of(node: Node, bytes: &[u8]) -> String {
    node.utf8_text(bytes).unwrap_or("").to_string()
}

fn handle_call(file: &str, text: &str, lang: &str, call: Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    let Some(fn_node) = call.child_by_field_name("function") else { return };
    let Some(args) = call.child_by_field_name("arguments") else { return };
    let ftext = text_of(fn_node, bytes);

    let (method, url_node): (String, Option<Node>) = if ftext == "fetch" {
        let mut url = None;
        let mut method = "GET".to_string();
        let mut cursor = args.walk();
        for child in args.children(&mut cursor) {
            match child.kind() {
                "string" | "template_string" | "binary_expression" => {
                    if url.is_none() {
                        url = Some(child);
                    }
                }
                "object_expression" => {
                    if let Some(m) = method_prop(&child, bytes) {
                        method = m;
                    }
                }
                _ => {}
            }
        }
        (method, url)
    } else if fn_node.kind() == "member_expression" {
        let obj = fn_node.child_by_field_name("object").map(|n| text_of(n, bytes)).unwrap_or_default();
        let prop = fn_node.child_by_field_name("property").map(|n| text_of(n, bytes)).unwrap_or_default();
        if obj != "axios" {
            return;
        }
        let mut url = None;
        let mut cursor = args.walk();
        for child in args.children(&mut cursor) {
            if matches!(child.kind(), "string" | "template_string" | "binary_expression") {
                url = Some(child);
                break;
            }
        }
        (prop.to_uppercase(), url)
    } else {
        return;
    };

    let Some(url_node) = url_node else { return };
    let Some(path) = url_path(&url_node, bytes) else { return };
    let segs = normalize_route_path(&path);
    let name = format!("{} /{}", method.to_uppercase(), segs.join("/"));
    out.push(ContractNode::new(
        NodeKind::FetchCall,
        lang,
        file,
        url_node.start_position().row as u32 + 1,
        name,
        method,
        path,
    ));
}

fn method_prop(obj: &Node, bytes: &[u8]) -> Option<String> {
    let mut cursor = obj.walk();
    for child in obj.children(&mut cursor) {
        if child.kind() == "pair" {
            let key = child.child_by_field_name("key").map(|n| text_of(n, bytes)).unwrap_or_default();
            if key == "method" {
                let val = child.child_by_field_name("value").map(|n| text_of(n, bytes)).unwrap_or_default();
                return Some(val.trim_matches('"').trim_matches('\'').to_uppercase());
            }
        }
    }
    None
}

fn url_path(node: &Node, bytes: &[u8]) -> Option<String> {
    match node.kind() {
        "string" => Some(text_of(*node, bytes).trim_matches('"').trim_matches('\'').to_string()),
        "template_string" => {
            let t = text_of(*node, bytes).trim_matches('`').to_string();
            Some(RE_TEMPLATE_SUB.replace_all(&t, "*").to_string())
        }
        "binary_expression" => {
            let mut s = String::new();
            let mut cursor = node.walk();
            for c in node.children(&mut cursor) {
                match c.kind() {
                    "string" => s.push_str(c.utf8_text(bytes).ok()?.trim_matches('"').trim_matches('\'')),
                    "template_string" => {
                        let t = c.utf8_text(bytes).ok()?;
                        s.push_str(RE_TEMPLATE_SUB.replace_all(t.trim_matches('`'), "*").as_ref());
                    }
                    "+" => {}
                    _ => {
                        if s.ends_with('/') {
                            s.push('*');
                        } else if !s.is_empty() {
                            s.push_str("/*");
                        }
                    }
                }
            }
            Some(s)
        }
        _ => None,
    }
}

fn handle_object_type(
    file: &str,
    lang: &str,
    text: &str,
    name_node: Option<Node>,
    body_node: Option<Node>,
    shape: &str,
    out: &mut Vec<ContractNode>,
) {
    let bytes = text.as_bytes();
    let Some(name_node) = name_node else { return };
    let name = text_of(name_node, bytes);
    let Some(body) = body_node else { return };
    let line = name_node.start_position().row as u32 + 1;
    out.push(ContractNode::new(NodeKind::JsonField, lang, file, line, name.clone(), shape.to_string(), String::new()));
    let mut cursor = body.walk();
    for child in body.children(&mut cursor) {
        if child.kind() == "property_signature" {
            let fname = child.child_by_field_name("name").map(|n| text_of(n, bytes)).unwrap_or_default();
            let fty = child
                .child_by_field_name("type")
                .map(|n| text_of(n, bytes))
                .unwrap_or_default();
            let fty = fty.trim_start_matches(':').trim().to_string();
            if fname.is_empty() {
                continue;
            }
            out.push(ContractNode::new(
                NodeKind::JsonField,
                lang,
                file,
                child.start_position().row as u32 + 1,
                format!("{name}.{fname}"),
                name.clone(),
                fty,
            ));
        }
    }
}

fn handle_member(file: &str, lang: &str, text: &str, node: Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    let Some(obj) = node.child_by_field_name("object") else { return };
    if obj.kind() != "member_expression" {
        return;
    }
    let o1 = obj.child_by_field_name("object").map(|n| text_of(n, bytes)).unwrap_or_default();
    let o2 = obj.child_by_field_name("property").map(|n| text_of(n, bytes)).unwrap_or_default();
    if o1 != "process" || o2 != "env" {
        return;
    }
    let key = node.child_by_field_name("property").map(|n| text_of(n, bytes)).unwrap_or_default();
    if key.is_empty() {
        return;
    }
    out.push(ContractNode::new(NodeKind::EnvRead, lang, file, node.start_position().row as u32 + 1, key, "process.env".to_string(), String::new()));
}

fn handle_subscript(file: &str, lang: &str, text: &str, node: Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    let Some(obj) = node.child_by_field_name("object") else { return };
    if obj.kind() == "member_expression" {
        let o1 = obj.child_by_field_name("object").map(|n| text_of(n, bytes)).unwrap_or_default();
        let o2 = obj.child_by_field_name("property").map(|n| text_of(n, bytes)).unwrap_or_default();
        if o1 == "process" && o2 == "env" {
            if let Some(sub) = node.child_by_field_name("subscript") {
                let key = text_of(sub, bytes).trim_matches('"').trim_matches('\'').to_string();
                if !key.is_empty() {
                    out.push(ContractNode::new(NodeKind::EnvRead, lang, file, node.start_position().row as u32 + 1, key, "process.env[]".to_string(), String::new()));
                }
            }
        }
    }
}
