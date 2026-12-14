//! Go extractor: `net/http` HandleFunc/Handle and gin/echo-style `r.GET(...)`
//! route registrations (producers), structs with `json:"..."` tags (JSON field
//! producers), `os.Getenv` reads (consumers), inline SQL strings (consumers).

use crate::extract::sql;
use crate::ir::{normalize_route_path, ContractNode, NodeKind};
use regex::Regex;
use std::sync::LazyLock;
use tree_sitter::{Node, Parser, Query, QueryCursor};

static RE_STRUCT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)type\s+([A-Za-z_]\w*)\s+struct\s*\{([^}]*)\}"#).unwrap());
static RE_STRUCT_FIELD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^\s*[A-Za-z_]\w*\s+[\w\[\]\*., ]+?`json:"([^",]+)"#).unwrap());

const UPPER_METHODS: [&str; 7] = ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];

fn line_of(text: &str, byte_offset: usize) -> u32 {
    text[..byte_offset.min(text.len())].matches('\n').count() as u32 + 1
}

fn text_of(node: Node, bytes: &[u8]) -> String {
    node.utf8_text(bytes).unwrap_or("").to_string()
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

pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let language: tree_sitter::Language = tree_sitter_go::LANGUAGE.into();
    let mut parser = Parser::new();
    if parser.set_language(&language).is_err() {
        return;
    }
    let Some(tree) = parser.parse(text, None) else { return };
    let root = tree.root_node();
    let bytes = text.as_bytes();

    // routes: http.HandleFunc("/api/x", h), r.GET("/api/x", h), e.POST(...)
    run_query(&language, root, bytes, "(call_expression) @c", |call| {
        let Some(fn_node) = call.child_by_field_name("function") else { return };
        if fn_node.kind() != "selector_expression" {
            return;
        }
        let obj = fn_node.child_by_field_name("operand").map(|n| text_of(n, bytes)).unwrap_or_default();
        let field = fn_node.child_by_field_name("field").map(|n| text_of(n, bytes)).unwrap_or_default();
        let method = if UPPER_METHODS.contains(&field.as_str()) {
            field.clone()
        } else if (field == "HandleFunc" || field == "Handle") && obj == "http" {
            "GET".to_string()
        } else {
            return;
        };
        let Some(args) = call.child_by_field_name("arguments") else { return };
        let mut ac = args.walk();
        let mut children = args.children(&mut ac);
        let Some(path) = children
            .find(|c| c.kind() == "interpreted_string_literal")
            .and_then(|c| c.utf8_text(bytes).ok())
            .map(|s| s.trim_matches('"').to_string())
        else {
            return;
        };
        let segs = normalize_route_path(&path);
        out.push(ContractNode::new(
            NodeKind::Route,
            "go",
            file,
            call.start_position().row as u32 + 1,
            format!("{} /{}", method, segs.join("/")),
            method.to_lowercase(),
            path,
        ));
    });

    // os.Getenv("KEY")
    run_query(&language, root, bytes, "(call_expression) @c", |call| {
        let Some(fn_node) = call.child_by_field_name("function") else { return };
        if fn_node.kind() != "selector_expression" {
            return;
        }
        let obj = fn_node.child_by_field_name("operand").map(|n| text_of(n, bytes)).unwrap_or_default();
        let field = fn_node.child_by_field_name("field").map(|n| text_of(n, bytes)).unwrap_or_default();
        if obj != "os" || field != "Getenv" {
            return;
        }
        let Some(args) = call.child_by_field_name("arguments") else { return };
        let mut ac = args.walk();
        let mut children = args.children(&mut ac);
        if let Some(key) = children
            .find(|c| c.kind() == "interpreted_string_literal")
            .and_then(|c| c.utf8_text(bytes).ok())
            .map(|s| s.trim_matches('"').to_string())
        {
            if !key.is_empty() {
                out.push(ContractNode::new(
                    NodeKind::EnvRead,
                    "go",
                    file,
                    call.start_position().row as u32 + 1,
                    key,
                    "os.Getenv".to_string(),
                    String::new(),
                ));
            }
        }
    });

    // SQL string literals (interpreted "..." and raw `...`)
    run_query(&language, root, bytes, "[(interpreted_string_literal) (raw_string_literal)] @s", |n| {
        if let Ok(s) = n.utf8_text(bytes) {
            let inner = s.trim_matches('"').trim_matches('`').to_string();
            if sql::looks_like_sql(&inner) {
                sql::push_sql_string_refs(file, "go", text, n.start_position().row as u32 + 1, &inner, out);
            }
        }
    });

    // structs with json tags: type Order struct { ID int `json:"id"` }
    for cap in RE_STRUCT.captures_iter(text) {
        let sname = &cap[1];
        let body = &cap[2];
        let base = cap.get(0).unwrap().start();
        let line = line_of(text, base);
        let mut any = false;
        for f in RE_STRUCT_FIELD.captures_iter(body) {
            any = true;
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "go",
                file,
                line_of(text, cap.get(2).unwrap().start() + f.get(0).unwrap().start()),
                format!("{sname}.{}", &f[1]),
                sname.to_string(),
                String::new(),
            ));
        }
        if any {
            out.push(ContractNode::new(NodeKind::JsonField, "go", file, line, sname.to_string(), "struct".to_string(), String::new()));
        }
    }
}
