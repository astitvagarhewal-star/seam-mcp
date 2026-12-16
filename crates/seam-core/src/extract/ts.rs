//! TypeScript/JavaScript extractor: fetch/axios call consumers, TS interfaces
//! (JSON field consumers), `process.env.*` reads, and inline SQL strings.

use crate::extract::sql;
use crate::extract::util::{line_of, run_query, text_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{normalize_route_path, ContractNode, NodeKind};
use crate::lazy_re::{group, LazyRe};
use tree_sitter::Node;

static RE_TEMPLATE_SUB: LazyRe = LazyRe::new(r"\$\{[^}]*\}");
static RE_NEXT_HANDLER: LazyRe = LazyRe::new(
    r"(?m)^\s*export\s+(?:async\s+)?(?:function|const|let)\s+(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS)\b",
);

/// Extractor for `.ts/.tsx/.mts/.cts` (Lang::Ts) and `.js/.jsx/.mjs/.cjs` (Lang::Js).
pub struct TsExtractor(pub Lang);

impl ContractExtractor for TsExtractor {
    fn lang(&self) -> Lang {
        self.0
    }

    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>) {
        extract(file, text, self.0, out)
    }
}

pub fn extract(file: &str, text: &str, lang: Lang, out: &mut Vec<ContractNode>) {
    let language: tree_sitter::Language = match lang {
        Lang::Ts if file.ends_with(".tsx") || file.ends_with(".jsx") => {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        }
        Lang::Ts => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        _ => tree_sitter_javascript::LANGUAGE.into(),
    };
    let Some(tree) = crate::extract::util::parse(&language, text) else {
        return;
    };
    let root = tree.root_node();
    let bytes = text.as_bytes();
    let lang_str = lang.as_str();

    // axios instance aliases (`const api = axios.create(...)`, `const a = axios`)
    // and express app/router aliases (`const app = express()`, `const r = Router()`)
    let mut axios_aliases: std::collections::HashSet<String> = Default::default();
    let mut express_aliases: std::collections::HashSet<String> = Default::default();
    run_query(&language, root, bytes, "(variable_declarator) @v", |n| {
        let Some(name) = n.child_by_field_name("name") else {
            return;
        };
        let Some(value) = n.child_by_field_name("value") else {
            return;
        };
        let vtext = text_of(value, bytes);
        match value.kind() {
            "call_expression" => {
                if let Some(fn_node) = value.child_by_field_name("function") {
                    let ftext = text_of(fn_node, bytes);
                    if ftext == "axios"
                        || (ftext.starts_with("axios") && ftext.ends_with(".create"))
                    {
                        axios_aliases.insert(text_of(name, bytes));
                    }
                    if ftext == "express" || ftext == "express.Router" || ftext == "Router" {
                        express_aliases.insert(text_of(name, bytes));
                    }
                }
            }
            "identifier" if vtext == "axios" => {
                axios_aliases.insert(text_of(name, bytes));
            }
            _ => {}
        }
    });

    run_query(&language, root, bytes, "(call_expression) @c", |n| {
        handle_call(
            file,
            text,
            lang_str,
            n,
            &axios_aliases,
            &express_aliases,
            out,
        )
    });
    run_query(&language, root, bytes, "(interface_declaration) @i", |n| {
        handle_object_type(
            file,
            lang_str,
            text,
            n.child_by_field_name("name"),
            n.child_by_field_name("body"),
            "interface",
            out,
        )
    });
    run_query(&language, root, bytes, "(type_alias_declaration) @t", |n| {
        handle_object_type(
            file,
            lang_str,
            text,
            n.child_by_field_name("name"),
            n.child_by_field_name("value"),
            "type",
            out,
        )
    });
    run_query(&language, root, bytes, "(member_expression) @m", |n| {
        handle_member(file, lang_str, text, n, out)
    });
    run_query(&language, root, bytes, "(subscript_expression) @s", |n| {
        handle_subscript(file, lang_str, text, n, out)
    });
    run_query(
        &language,
        root,
        bytes,
        "[(string) (template_string)] @str",
        |n| {
            if let Ok(s) = n.utf8_text(bytes) {
                let inner = s.trim_matches('"').trim_matches('\'').trim_matches('`');
                if sql::looks_like_sql(inner) {
                    sql::push_sql_string_refs(
                        file,
                        lang_str,
                        text,
                        n.start_position().row as u32 + 1,
                        inner,
                        out,
                    );
                }
            }
        },
    );
    extract_next_routes(file, text, lang_str, out);
}

/// Next.js App Router route handlers: `app/api/orders/[id]/route.ts` exporting
/// `GET`/`POST`/... functions become Route producers.
fn extract_next_routes(file: &str, text: &str, lang: &str, out: &mut Vec<ContractNode>) {
    let p = file.replace('\\', "/");
    let lower = p.to_lowercase();
    let suffix = [
        "/route.ts",
        "/route.tsx",
        "/route.js",
        "/route.jsx",
        "/route.mts",
        "/route.mjs",
    ]
    .iter()
    .find(|s| lower.ends_with(*s))
    .copied();
    let Some(suffix) = suffix else { return };
    let dir_part = &p[..p.len() - suffix.len()];
    let rel = if let Some(idx) = dir_part.find("/app/") {
        &dir_part[idx + 5..]
    } else if let Some(rest) = dir_part.strip_prefix("app/") {
        rest
    } else if let Some(rest) = dir_part.strip_prefix("src/app/") {
        rest
    } else if dir_part == "app" || dir_part == "src/app" {
        ""
    } else {
        return;
    };
    let route = format!(
        "/{}",
        rel.split('/')
            .filter(|seg| !seg.is_empty())
            .filter(|seg| !(seg.starts_with('(') && seg.ends_with(')')) && !seg.starts_with('@'))
            .collect::<Vec<_>>()
            .join("/")
    );
    let segs = normalize_route_path(&route);
    let segs_joined = segs.join("/");
    for cap in RE_NEXT_HANDLER.captures_iter(text) {
        let method = group(&cap, 1).to_uppercase();
        out.push(ContractNode::new(
            NodeKind::Route,
            lang,
            file,
            line_of(text, cap.get(0).map(|m| m.start()).unwrap_or(0)),
            format!("{method} /{segs_joined}"),
            method.to_lowercase(),
            route.clone(),
        ));
    }
}

/// Recursively collect string/template literals under `node`.
fn collect_strings<'a>(node: Node<'a>, bytes: &[u8], acc: &mut Vec<(Node<'a>, String)>) {
    if matches!(node.kind(), "string" | "template_string") {
        if let Ok(s) = node.utf8_text(bytes) {
            acc.push((
                node,
                s.trim_matches('"')
                    .trim_matches('\'')
                    .trim_matches('`')
                    .to_string(),
            ));
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_strings(child, bytes, acc);
    }
}

/// First string literal anywhere under `node`.
fn first_string(node: Node, bytes: &[u8]) -> Option<String> {
    if node.kind() == "string" {
        return node
            .utf8_text(bytes)
            .ok()
            .map(|s| s.trim_matches('"').trim_matches('\'').to_string());
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if let Some(s) = first_string(child, bytes) {
            return Some(s);
        }
    }
    None
}

const HTTP_VERBS: [&str; 6] = ["get", "post", "put", "delete", "patch", "head"];

fn handle_call(
    file: &str,
    text: &str,
    lang: &str,
    call: Node,
    axios_aliases: &std::collections::HashSet<String>,
    express_aliases: &std::collections::HashSet<String>,
    out: &mut Vec<ContractNode>,
) {
    let bytes = text.as_bytes();
    let Some(fn_node) = call.child_by_field_name("function") else {
        return;
    };
    let Some(args) = call.child_by_field_name("arguments") else {
        return;
    };
    let ftext = text_of(fn_node, bytes);

    // React Query / TanStack: string paths in useQuery/useInfiniteQuery/useMutation args
    if matches!(
        ftext.as_str(),
        "useQuery" | "useInfiniteQuery" | "useMutation"
    ) {
        let mut strings = Vec::new();
        collect_strings(args, bytes, &mut strings);
        for (node, inner) in strings {
            if inner.starts_with('/') {
                let segs = normalize_route_path(&inner);
                out.push(ContractNode::new(
                    NodeKind::FetchCall,
                    lang,
                    file,
                    node.start_position().row as u32 + 1,
                    format!("GET /{}", segs.join("/")),
                    "GET".to_string(),
                    inner,
                ));
            }
        }
        return;
    }

    // Drizzle ORM schema: pgTable("users", { id: integer("id"), ... }) -> Column producers
    if ["pgTable", "mysqlTable", "sqliteTable"]
        .iter()
        .any(|t| ftext == *t || ftext.ends_with(&format!(".{t}")))
    {
        let mut cursor = args.walk();
        let mut kids = args.named_children(&mut cursor);
        let Some(table_node) = kids.next() else {
            return;
        };
        if table_node.kind() != "string" {
            return;
        }
        let table = table_node
            .utf8_text(bytes)
            .ok()
            .unwrap_or("")
            .trim_matches('"')
            .trim_matches('\'')
            .to_lowercase();
        if let Some(obj) = kids.next() {
            if matches!(obj.kind(), "object" | "object_expression") {
                let mut oc = obj.walk();
                for pair in obj.children(&mut oc) {
                    if pair.kind() != "pair" {
                        continue;
                    }
                    let Some(key) = pair.child_by_field_name("key") else {
                        continue;
                    };
                    let key_text = text_of(key, bytes);
                    let value = pair.child_by_field_name("value");
                    let col = value
                        .and_then(|v| first_string(v, bytes))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| key_text.clone())
                        .to_lowercase();
                    let detail = value
                        .and_then(|v| v.child_by_field_name("function"))
                        .map(|f| text_of(f, bytes))
                        .unwrap_or_default();
                    out.push(ContractNode::new(
                        NodeKind::Column,
                        lang,
                        file,
                        pair.start_position().row as u32 + 1,
                        format!("{table}.{col}"),
                        "present".to_string(),
                        detail,
                    ));
                }
            }
        }
        return;
    }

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
                "object" | "object_expression" => {
                    if let Some(m) = method_prop(&child, bytes) {
                        method = m;
                    }
                }
                _ => {}
            }
        }
        (method, url)
    } else if fn_node.kind() == "member_expression" {
        let obj = fn_node
            .child_by_field_name("object")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        let prop = fn_node
            .child_by_field_name("property")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();

        // Express-style route registration: app.get("/api/x", handler) -> Route producer
        if express_aliases.contains(&obj) && HTTP_VERBS.contains(&prop.to_lowercase().as_str()) {
            let mut cursor = args.walk();
            let url = args.children(&mut cursor).find(|c| {
                matches!(c.kind(), "string" | "template_string")
                    && c.utf8_text(bytes)
                        .map(|s| {
                            s.trim_matches('"')
                                .trim_matches('\'')
                                .trim_matches('`')
                                .starts_with('/')
                        })
                        .unwrap_or(false)
            });
            if let Some(url_node) = url {
                if let Some(path) = url_path(&url_node, bytes) {
                    let segs = normalize_route_path(&path);
                    out.push(ContractNode::new(
                        NodeKind::Route,
                        lang,
                        file,
                        url_node.start_position().row as u32 + 1,
                        format!("{} /{}", prop.to_uppercase(), segs.join("/")),
                        prop.to_lowercase(),
                        path,
                    ));
                }
            }
            return;
        }

        // axios, direct or via an aliased instance: api.get("/api/x") -> FetchCall consumer
        if obj != "axios" && !axios_aliases.contains(&obj) {
            return;
        }
        let mut url = None;
        let mut cursor = args.walk();
        for child in args.children(&mut cursor) {
            if matches!(
                child.kind(),
                "string" | "template_string" | "binary_expression"
            ) {
                url = Some(child);
                break;
            }
        }
        (prop.to_uppercase(), url)
    } else {
        return;
    };

    let Some(url_node) = url_node else { return };
    let Some(path) = url_path(&url_node, bytes) else {
        return;
    };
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
            let key = child
                .child_by_field_name("key")
                .map(|n| text_of(n, bytes))
                .unwrap_or_default();
            if key == "method" {
                let val = child
                    .child_by_field_name("value")
                    .map(|n| text_of(n, bytes))
                    .unwrap_or_default();
                return Some(val.trim_matches('"').trim_matches('\'').to_uppercase());
            }
        }
    }
    None
}

fn url_path(node: &Node, bytes: &[u8]) -> Option<String> {
    match node.kind() {
        "string" => Some(
            text_of(*node, bytes)
                .trim_matches('"')
                .trim_matches('\'')
                .to_string(),
        ),
        "template_string" => {
            let t = text_of(*node, bytes).trim_matches('`').to_string();
            Some(RE_TEMPLATE_SUB.replace_all(&t, "*").to_string())
        }
        "binary_expression" => {
            let mut s = String::new();
            let mut cursor = node.walk();
            for c in node.children(&mut cursor) {
                match c.kind() {
                    "string" => s.push_str(
                        c.utf8_text(bytes)
                            .ok()?
                            .trim_matches('"')
                            .trim_matches('\''),
                    ),
                    "template_string" => {
                        let t = c.utf8_text(bytes).ok()?;
                        s.push_str(
                            RE_TEMPLATE_SUB
                                .replace_all(t.trim_matches('`'), "*")
                                .as_ref(),
                        );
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
    out.push(ContractNode::new(
        NodeKind::JsonField,
        lang,
        file,
        line,
        name.clone(),
        shape.to_string(),
        String::new(),
    ));
    let mut fields = Vec::new();
    collect_ts_properties(body, bytes, &mut fields);
    let ignores = IgnoreLines::parse(text);
    for (node, fname, fty) in fields {
        if fname.is_empty() || ignores.is_ignored(node.start_position().row as u32 + 1) {
            continue;
        }
        out.push(ContractNode::new(
            NodeKind::JsonField,
            lang,
            file,
            node.start_position().row as u32 + 1,
            format!("{name}.{fname}"),
            name.clone(),
            fty,
        ));
    }
}

/// Collect `property_signature` members from an object type, descending through
/// transparent wrappers (`Readonly<...>`, intersections, unions, parenthesized
/// object types) without descending into a property's own nested type.
fn collect_ts_properties<'a>(
    node: Node<'a>,
    bytes: &[u8],
    acc: &mut Vec<(Node<'a>, String, String)>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "property_signature" => {
                let fname = child
                    .child_by_field_name("name")
                    .map(|n| text_of(n, bytes))
                    .unwrap_or_default();
                let fty = child
                    .child_by_field_name("type")
                    .map(|n| text_of(n, bytes))
                    .unwrap_or_default();
                let fty = fty.trim_start_matches(':').trim().to_string();
                acc.push((child, fname, fty));
            }
            "object_type" | "generic_type" | "type_arguments" | "intersection_type"
            | "union_type" | "parenthesized_type" => collect_ts_properties(child, bytes, acc),
            _ => {}
        }
    }
}

fn handle_member(file: &str, lang: &str, text: &str, node: Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    let Some(obj) = node.child_by_field_name("object") else {
        return;
    };
    if obj.kind() != "member_expression" {
        return;
    }
    let o1 = obj
        .child_by_field_name("object")
        .map(|n| text_of(n, bytes))
        .unwrap_or_default();
    let o2 = obj
        .child_by_field_name("property")
        .map(|n| text_of(n, bytes))
        .unwrap_or_default();
    if o1 != "process" || o2 != "env" {
        return;
    }
    let key = node
        .child_by_field_name("property")
        .map(|n| text_of(n, bytes))
        .unwrap_or_default();
    if key.is_empty() {
        return;
    }
    out.push(ContractNode::new(
        NodeKind::EnvRead,
        lang,
        file,
        node.start_position().row as u32 + 1,
        key,
        "process.env".to_string(),
        String::new(),
    ));
}

fn handle_subscript(file: &str, lang: &str, text: &str, node: Node, out: &mut Vec<ContractNode>) {
    let bytes = text.as_bytes();
    let Some(obj) = node.child_by_field_name("object") else {
        return;
    };
    if obj.kind() == "member_expression" {
        let o1 = obj
            .child_by_field_name("object")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        let o2 = obj
            .child_by_field_name("property")
            .map(|n| text_of(n, bytes))
            .unwrap_or_default();
        if o1 == "process" && o2 == "env" {
            if let Some(sub) = node.child_by_field_name("subscript") {
                let key = text_of(sub, bytes)
                    .trim_matches('"')
                    .trim_matches('\'')
                    .to_string();
                if !key.is_empty() {
                    out.push(ContractNode::new(
                        NodeKind::EnvRead,
                        lang,
                        file,
                        node.start_position().row as u32 + 1,
                        key,
                        "process.env[]".to_string(),
                        String::new(),
                    ));
                }
            }
        }
    }
}
