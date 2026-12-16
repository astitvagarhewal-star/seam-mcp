//! Go extractor: `net/http` HandleFunc/Handle and gin/echo-style `r.GET(...)`
//! route registrations (producers), structs with `json:"..."` tags (JSON field
//! producers), `os.Getenv` reads (consumers), inline SQL strings (consumers).

use crate::extract::sql;
use crate::extract::util::{line_of, run_query, text_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{normalize_route_path, ContractNode, NodeKind};
use crate::lazy_re::{group, group_start, LazyRe};

static RE_STRUCT: LazyRe = LazyRe::new(r#"(?s)type\s+([A-Za-z_]\w*)\s+struct\s*\{([^}]*)\}"#);
static RE_STRUCT_FIELD: LazyRe =
    LazyRe::new(r#"(?m)^\s*([A-Za-z_]\w*)\s+([^\n`]+?)\s+`json:"([^"]*)"#);

const UPPER_METHODS: [&str; 7] = ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];

/// Extractor for `.go` files.
pub struct GoExtractor;

impl ContractExtractor for GoExtractor {
    fn lang(&self) -> Lang {
        Lang::Go
    }

    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>) {
        extract(file, text, out)
    }
}

pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let language: tree_sitter::Language = tree_sitter_go::LANGUAGE.into();
    let Some(tree) = crate::extract::util::parse(&language, text) else {
        return;
    };
    let root = tree.root_node();
    let bytes = text.as_bytes();

    // routes: http.HandleFunc("/api/x", h), r.GET("/api/x", h), e.POST(...)
    run_query(&language, root, bytes, "(call_expression) @c", |call| {
        let Some(fn_node) = call.child_by_field_name("function") else {
            return;
        };
        if fn_node.kind() != "selector_expression" {
            return;
        }
        let obj = fn_node
            .child_by_field_name("operand")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        let field = fn_node
            .child_by_field_name("field")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        let mut method = if UPPER_METHODS.contains(&field.as_str()) {
            field.clone()
        } else if (field == "HandleFunc" || field == "Handle") && obj == "http" {
            "GET".to_string()
        } else {
            return;
        };
        let Some(args) = call.child_by_field_name("arguments") else {
            return;
        };
        let mut ac = args.walk();
        let mut children = args.children(&mut ac);
        let Some(mut path) = children
            .find(|c| c.kind() == "interpreted_string_literal")
            .and_then(|c| c.utf8_text(bytes).ok())
            .map(|s| s.trim_matches('"').to_string())
        else {
            return;
        };
        // Go 1.22 net/http patterns: "GET /api/orders/{id}"
        if let Some((m, p)) = path.split_once(' ') {
            let upper = m.to_uppercase();
            if UPPER_METHODS.contains(&upper.as_str()) {
                method = upper;
                path = p.trim().to_string();
            }
        }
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
        let Some(fn_node) = call.child_by_field_name("function") else {
            return;
        };
        if fn_node.kind() != "selector_expression" {
            return;
        }
        let obj = fn_node
            .child_by_field_name("operand")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        let field = fn_node
            .child_by_field_name("field")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        if obj != "os" || (field != "Getenv" && field != "LookupEnv") {
            return;
        }
        let Some(args) = call.child_by_field_name("arguments") else {
            return;
        };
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
    run_query(
        &language,
        root,
        bytes,
        "[(interpreted_string_literal) (raw_string_literal)] @s",
        |n| {
            if let Ok(s) = n.utf8_text(bytes) {
                let inner = s.trim_matches('"').trim_matches('`').to_string();
                if sql::looks_like_sql(&inner) {
                    sql::push_sql_string_refs(
                        file,
                        "go",
                        text,
                        n.start_position().row as u32 + 1,
                        &inner,
                        out,
                    );
                }
            }
        },
    );

    // structs with json tags: type Order struct { ID int `json:"id"` }
    let ignores = IgnoreLines::parse(text);
    for cap in RE_STRUCT.captures_iter(text) {
        let sname = group(&cap, 1);
        let body = group(&cap, 2);
        let base = group_start(&cap, 0);
        let line = line_of(text, base);
        let mut any = false;
        for f in RE_STRUCT_FIELD.captures_iter(body) {
            let field_line = line_of(text, group_start(&cap, 2) + group_start(&f, 0));
            if ignores.is_ignored(field_line) {
                continue;
            }
            let go_name = group(&f, 1);
            let ty = group(&f, 2).trim().to_string();
            let tag = group(&f, 3);
            let tag_name = tag.split(',').next().unwrap_or("").trim();
            if tag_name == "-" {
                continue;
            }
            let wire = if tag_name.is_empty() {
                go_name
            } else {
                tag_name
            };
            any = true;
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "go",
                file,
                field_line,
                format!("{sname}.{wire}"),
                sname.to_string(),
                ty,
            ));
        }
        if any {
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "go",
                file,
                line,
                sname.to_string(),
                "struct".to_string(),
                String::new(),
            ));
        }
    }
}
