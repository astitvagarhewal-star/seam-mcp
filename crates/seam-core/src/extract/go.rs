//! Go extractor: `net/http` HandleFunc/Handle and gin/echo-style `r.GET(...)`
//! route registrations (producers), structs with `json:"..."` tags (JSON field
//! producers), `os.Getenv` reads (consumers), inline SQL strings (consumers).

use crate::extract::sql;
use crate::extract::util::{run_query, text_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{normalize_route_path, ContractNode, NodeKind};
use crate::lazy_re::{group as re_group, LazyRe};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

const UPPER_METHODS: [&str; 8] = [
    "GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS", "TRACE",
];

static RE_GROUP_ASSIGN: LazyRe = LazyRe::new(
    r#"(?m)^[ \t]*([A-Za-z_]\w*)\s*:?=\s*([A-Za-z_]\w*)\.(?:Group|Route)\(\s*["`]([^"`]*)["`]"#,
);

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

    // Route groups declared through `api := r.Group("/api")` or `Route(...)`;
    // group prefixes are prepended to routes registered on the child router.
    let group_prefixes: HashMap<String, (String, String)> = RE_GROUP_ASSIGN
        .captures_iter(text)
        .iter()
        .filter_map(|cap| {
            let var = re_group(cap, 1).to_string();
            let parent = re_group(cap, 2).to_string();
            let prefix = re_group(cap, 3).to_string();
            if var == parent {
                None
            } else {
                Some((var, (parent, prefix)))
            }
        })
        .collect();

    // routes: http.HandleFunc("/api/x", h), r.GET("/api/x", h), e.POST(...),
    // Chi-style r.Get(...), Gin/Echo groups, and closure-scoped Route groups.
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
        let mut method = match field.as_str() {
            "GET" | "Get" => "GET",
            "POST" | "Post" => "POST",
            "PUT" | "Put" => "PUT",
            "DELETE" | "Delete" => "DELETE",
            "PATCH" | "Patch" => "PATCH",
            "HEAD" | "Head" => "HEAD",
            "OPTIONS" | "Options" => "OPTIONS",
            "TRACE" | "Trace" => "TRACE",
            "HandleFunc" | "Handle" if obj == "http" => "GET",
            _ => return,
        }
        .to_string();
        let Some(args) = call.child_by_field_name("arguments") else {
            return;
        };
        let Some(path_node) = first_string_arg(args) else {
            return;
        };
        let Some(mut path) = decode_go_string(path_node, bytes) else {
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
        let ancestor = route_ancestor_prefix(call, bytes);
        let var_prefix = resolve_group_prefix(&obj, &group_prefixes);
        if !ancestor.is_empty() || !var_prefix.is_empty() {
            let mut combined = path;
            if !var_prefix.is_empty() {
                combined = join_route_path(&var_prefix, &combined);
            }
            if !ancestor.is_empty() {
                combined = join_route_path(&ancestor, &combined);
            }
            path = combined;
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
        if let Some(key_node) = first_string_arg(args) {
            if let Some(key) = decode_go_string(key_node, bytes) {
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

    // Structs and their tags (json > db > gorm:"column:..." > Go field name),
    // with local embedded-struct promotion and SQL/ORM type normalization.
    let ignores = IgnoreLines::parse(text);
    extract_structs(&language, root, file, bytes, &ignores, out);
}

// ---------------------------------------------------------------------------
// Route literals and router groups
// ---------------------------------------------------------------------------

fn first_string_arg(args: Node) -> Option<Node> {
    let mut cursor = args.walk();
    let found = args.children(&mut cursor).find(|c| {
        matches!(
            c.kind(),
            "interpreted_string_literal" | "raw_string_literal"
        )
    });
    found
}

fn decode_go_string(node: Node, bytes: &[u8]) -> Option<String> {
    let raw = node.utf8_text(bytes).ok()?;
    if node.kind() == "raw_string_literal" {
        return Some(raw.trim_matches('`').to_string());
    }
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(esc) = chars.next() {
                out.push(match esc {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '"' => '"',
                    '\\' => '\\',
                    '\'' => '\'',
                    other => other,
                });
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn route_group_path(call: Node, bytes: &[u8]) -> Option<String> {
    let fn_node = call.child_by_field_name("function")?;
    if fn_node.kind() != "selector_expression" {
        return None;
    }
    let field = fn_node.child_by_field_name("field")?;
    let field_name = field.utf8_text(bytes).ok()?;
    if field_name != "Route" && field_name != "Group" {
        return None;
    }
    let args = call.child_by_field_name("arguments")?;
    let path_node = first_string_arg(args)?;
    decode_go_string(path_node, bytes)
}

fn route_ancestor_prefix(call: Node, bytes: &[u8]) -> String {
    let mut prefixes = Vec::new();
    let mut cur = call.parent();
    while let Some(node) = cur {
        if node.kind() == "call_expression" {
            if let Some(path) = route_group_path(node, bytes) {
                prefixes.push(path);
            }
        }
        cur = node.parent();
    }
    prefixes.reverse();
    prefixes
        .into_iter()
        .fold(String::new(), |acc, p| join_route_path(&acc, &p))
}

fn resolve_group_prefix(var: &str, map: &HashMap<String, (String, String)>) -> String {
    let mut chain = Vec::new();
    let mut cur = var.to_string();
    let mut seen: HashSet<String> = HashSet::new();
    while seen.insert(cur.clone()) {
        let Some((parent, prefix)) = map.get(&cur) else {
            break;
        };
        chain.push(prefix.clone());
        cur = parent.clone();
    }
    chain.reverse();
    chain
        .into_iter()
        .fold(String::new(), |acc, p| join_route_path(&acc, &p))
}

fn join_route_path(prefix: &str, path: &str) -> String {
    let p = prefix.trim().trim_end_matches('/');
    let s = path.trim().trim_start_matches('/');
    if p.is_empty() {
        if path.trim().starts_with('/') {
            path.trim().to_string()
        } else {
            format!("/{s}")
        }
    } else if s.is_empty() {
        p.to_string()
    } else {
        format!("{p}/{s}")
    }
}

// ---------------------------------------------------------------------------
// Go structs: tags, embedded structs, and sqlc/GORM/Ent type normalization
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct GoFieldDef {
    names: Vec<String>,
    ty: String,
    tag: Option<String>,
    line: u32,
    ignored: bool,
    embedded: bool,
    embed_name: Option<String>,
}

struct GoStructDef {
    name: String,
    line: u32,
    ignored: bool,
    fields: Vec<GoFieldDef>,
}

fn extract_structs(
    language: &tree_sitter::Language,
    root: Node,
    file: &str,
    bytes: &[u8],
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
) {
    let mut defs: Vec<GoStructDef> = Vec::new();
    run_query(language, root, bytes, "(type_spec) @t", |spec| {
        let Some(name) = spec.child_by_field_name("name").map(|n| text_of(n, bytes)) else {
            return;
        };
        let Some(ty_node) = spec.child_by_field_name("type") else {
            return;
        };
        if ty_node.kind() != "struct_type" {
            return;
        }
        let line = spec.start_position().row as u32 + 1;
        let end_line = spec.end_position().row as u32 + 1;
        let ignored = ignores.is_ignored(line) || ignores.is_ignored(end_line);
        let fields = collect_struct_fields(ty_node, bytes, ignores);
        defs.push(GoStructDef {
            name,
            line,
            ignored,
            fields,
        });
    });

    let by_name: HashMap<String, usize> = defs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.name.clone(), i))
        .collect();

    for (idx, def) in defs.iter().enumerate() {
        if def.ignored {
            continue;
        }
        let mut flattened: Vec<(String, String, u32)> = Vec::new();
        let mut visited: HashSet<usize> = HashSet::new();
        expand_struct_fields(idx, &defs, &by_name, &mut visited, &mut flattened, 0);
        if flattened.is_empty() {
            continue;
        }
        for (wire, detail, line) in &flattened {
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "go",
                file,
                *line,
                format!("{}.{}", def.name, wire),
                def.name.clone(),
                detail.clone(),
            ));
        }
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "go",
            file,
            def.line,
            def.name.clone(),
            "struct".to_string(),
            String::new(),
        ));
    }
}

fn collect_struct_fields(
    struct_node: Node,
    bytes: &[u8],
    ignores: &IgnoreLines,
) -> Vec<GoFieldDef> {
    let list = if let Some(body) = struct_node.child_by_field_name("body") {
        Some(body)
    } else {
        let mut c = struct_node.walk();
        let found = struct_node
            .children(&mut c)
            .find(|n| n.kind() == "field_declaration_list");
        found
    };
    let Some(list) = list else {
        return Vec::new();
    };
    let mut fields = Vec::new();
    let mut cursor = list.walk();
    for child in list.children(&mut cursor) {
        if child.kind() != "field_declaration" {
            continue;
        }
        let line = child.start_position().row as u32 + 1;
        let end_line = child.end_position().row as u32 + 1;
        let ignored = ignores.is_ignored(line) || ignores.is_ignored(end_line);
        let tag = child.child_by_field_name("tag").map(|n| text_of(n, bytes));
        let mut names = Vec::new();
        let mut cc = child.walk();
        for (i, c) in child.children(&mut cc).enumerate() {
            if child.field_name_for_child(i as u32) == Some("name")
                && c.kind() == "field_identifier"
            {
                names.push(text_of(c, bytes));
            }
        }
        let type_node = child.child_by_field_name("type");
        let raw_field_text = text_of(child, bytes);
        let embedded = names.is_empty();
        let embed_pointer = raw_field_text.trim_start().starts_with('*');
        let ty = type_node
            .map(|n| normalize_go_type_node(n, bytes))
            .unwrap_or_else(|| "unknown".to_string());
        let embed_name = if embedded {
            type_node
                .map(|n| text_of(n, bytes))
                .map(|t: String| embedded_type_name(&t))
                .filter(|n| !n.is_empty())
        } else {
            None
        };
        let ty = if embedded && embed_pointer && !ty.starts_with('*') {
            format!("*{ty}")
        } else {
            ty
        };
        fields.push(GoFieldDef {
            names,
            ty,
            tag,
            line,
            ignored,
            embedded,
            embed_name,
        });
    }
    fields
}

fn embedded_type_name(raw: &str) -> String {
    let t = raw.trim().trim_start_matches('*').trim();
    let t = t.split('[').next().unwrap_or(t).trim();
    t.rsplit('.').next().unwrap_or(t).trim().to_string()
}

fn expand_struct_fields(
    idx: usize,
    defs: &[GoStructDef],
    by_name: &HashMap<String, usize>,
    visited: &mut HashSet<usize>,
    out: &mut Vec<(String, String, u32)>,
    depth: usize,
) {
    if depth > 8 || !visited.insert(idx) {
        return;
    }
    let def = &defs[idx];
    if def.ignored {
        visited.remove(&idx);
        return;
    }
    let mut seen: HashSet<String> = out.iter().map(|(name, _, _)| name.clone()).collect();
    // Direct fields take precedence over promoted embedded fields.
    for field in &def.fields {
        if field.ignored || field.embedded {
            continue;
        }
        for go_name in &field.names {
            // Unexported fields are never serialized by encoding/json and are
            // ignored by GORM/sqlc, even when they carry a tag.
            if !is_exported(go_name) {
                continue;
            }
            let Some(wire) = resolve_wire_name(go_name, field.tag.as_deref()) else {
                continue;
            };
            if seen.insert(wire.clone()) {
                out.push((wire, field.ty.clone(), field.line));
            }
        }
    }
    for field in &def.fields {
        if field.ignored || !field.embedded {
            continue;
        }
        if let Some(tag) = field.tag.as_deref() {
            if let Some(wire) = resolve_wire_name("", Some(tag)) {
                if seen.insert(wire.clone()) {
                    out.push((wire, "object".to_string(), field.line));
                }
                continue;
            }
            if json_tag_skips(tag) {
                continue;
            }
        }
        let Some(embed_name) = field.embed_name.as_deref() else {
            continue;
        };
        if let Some(&target) = by_name.get(embed_name) {
            let mut promoted = Vec::new();
            expand_struct_fields(target, defs, by_name, visited, &mut promoted, depth + 1);
            for (wire, detail, line) in promoted {
                if seen.insert(wire.clone()) {
                    out.push((wire, detail, line));
                }
            }
        }
    }
    visited.remove(&idx);
}

/// Parse one struct tag into `(key, value)` pairs. Malformed tags are skipped.
/// Parsed as characters (not bytes) so non-ASCII tag values survive intact.
fn parse_struct_tag(raw: &str) -> Vec<(String, String)> {
    let mut s = raw.trim();
    if s.len() >= 2 && s.starts_with('`') && s.ends_with('`') {
        s = &s[1..s.len() - 1];
    } else if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s = &s[1..s.len() - 1];
        let unescaped = s.replace("\\\"", "\"");
        return parse_struct_tag(&unescaped);
    } else {
        return Vec::new();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let key_start = i;
        while i < chars.len() && chars[i] != ':' && !chars[i].is_whitespace() {
            i += 1;
        }
        let key: String = chars[key_start..i].iter().collect();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if chars.get(i) != Some(&':') {
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            continue;
        }
        i += 1;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if chars.get(i) != Some(&'"') {
            continue;
        }
        i += 1;
        let mut value = String::new();
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' && i + 1 < chars.len() {
                value.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                i += 1;
                break;
            }
            value.push(c);
            i += 1;
        }
        if !key.is_empty() {
            out.push((key, value));
        }
    }
    out
}

fn tag_value(tag: &str, key: &str) -> Option<String> {
    parse_struct_tag(tag)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

fn json_tag_name(tag: &str) -> Option<Option<String>> {
    let value = tag_value(tag, "json")?;
    let name = value.split(',').next().unwrap_or("").trim();
    if name == "-" {
        return Some(None);
    }
    if name.is_empty() {
        return Some(Some(String::new()));
    }
    Some(Some(name.to_string()))
}

fn json_tag_skips(tag: &str) -> bool {
    matches!(json_tag_name(tag), Some(None))
}

/// Go's visibility rule: a field is serialized only when its name starts with
/// an uppercase letter.
fn is_exported(name: &str) -> bool {
    name.chars()
        .next()
        .map(|c| c.is_uppercase())
        .unwrap_or(false)
}

fn resolve_wire_name(go_name: &str, tag: Option<&str>) -> Option<String> {
    if let Some(tag) = tag {
        if let Some(parsed) = json_tag_name(tag) {
            match parsed {
                None => return None,
                Some(name) if !name.is_empty() => return Some(name),
                _ => {}
            }
        }
        if let Some(db) = tag_value(tag, "db") {
            let name = db.split(',').next().unwrap_or("").trim();
            if !name.is_empty() && name != "-" {
                return Some(name.to_string());
            }
        }
        if let Some(gorm) = tag_value(tag, "gorm") {
            for option in gorm.split(';') {
                let option = option.trim();
                if let Some(name) = option.strip_prefix("column:") {
                    let name = name.split(',').next().unwrap_or("").trim();
                    if !name.is_empty() && name != "-" {
                        return Some(name.to_string());
                    }
                }
            }
        }
    }
    if go_name.is_empty() {
        None
    } else {
        Some(go_name.to_string())
    }
}

fn strip_outer_ptr(t: &str) -> (bool, &str) {
    let mut s = t.trim();
    let mut ptr = false;
    while let Some(rest) = s.strip_prefix('*') {
        ptr = true;
        s = rest.trim_start();
    }
    (ptr, s)
}

fn with_pointer(inner: String, pointer: bool) -> String {
    if pointer && !inner.starts_with('*') {
        format!("*{inner}")
    } else {
        inner
    }
}

fn normalize_go_type_node(node: Node, bytes: &[u8]) -> String {
    let raw = text_of(node, bytes);
    match node.kind() {
        "pointer_type" => {
            let inner_node = node
                .named_child(0)
                .or_else(|| node.child_by_field_name("type"));
            match inner_node {
                Some(child) => with_pointer(normalize_go_type_node(child, bytes), true),
                None => {
                    let (ptr, rest) = strip_outer_ptr(&raw);
                    with_pointer(normalize_go_type_text(rest), ptr)
                }
            }
        }
        "slice_type" | "array_type" => {
            let elem = node
                .child_by_field_name("element")
                .or_else(|| node.named_child(0));
            match elem {
                Some(child) => {
                    let inner = normalize_go_type_node(child, bytes);
                    if matches!(inner.as_str(), "byte" | "uint8") {
                        "[]byte".to_string()
                    } else {
                        format!("[]{inner}")
                    }
                }
                None => normalize_go_type_text(&raw),
            }
        }
        "map_type" | "struct_type" => "object".to_string(),
        "qualified_type" | "type_identifier" | "generic_type" => normalize_go_type_text(&raw),
        "interface_type" => "any".to_string(),
        "function_type" | "channel_type" => raw.trim().to_string(),
        _ => normalize_go_type_text(&raw),
    }
}

fn normalize_go_type_text(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return "unknown".to_string();
    }
    let (ptr, rest) = strip_outer_ptr(raw);
    if ptr {
        return with_pointer(normalize_go_type_text(rest), true);
    }
    if rest == "[]byte" || rest == "[]uint8" {
        return "[]byte".to_string();
    }
    if let Some(inner) = rest.strip_prefix("[]") {
        let inner = normalize_go_type_text(inner);
        return if matches!(inner.as_str(), "byte" | "uint8") {
            "[]byte".to_string()
        } else {
            format!("[]{inner}")
        };
    }
    if rest.starts_with('[') && rest.contains(']') {
        if let Some((_, inner)) = rest.split_once(']') {
            let inner = normalize_go_type_text(inner);
            return if matches!(inner.as_str(), "byte" | "uint8") {
                "[]byte".to_string()
            } else {
                format!("[]{inner}")
            };
        }
    }
    if rest.starts_with("map[") || rest.starts_with("struct") || rest == "object" {
        return "object".to_string();
    }
    if rest == "interface{}" || rest == "any" {
        return "any".to_string();
    }
    if rest.starts_with("func(") || rest.starts_with("chan ") || rest.starts_with("<-chan ") {
        return rest.to_string();
    }
    map_go_named_type(rest)
}

fn map_go_named_type(raw: &str) -> String {
    let raw = raw.trim();
    if let Some(inner) = raw
        .strip_prefix("sql.Null[")
        .and_then(|x| x.strip_suffix(']'))
    {
        let inner = normalize_go_type_text(inner);
        return with_pointer(inner, true);
    }
    match raw {
        "sql.NullString" | "sql.NullTime" => return "*string".to_string(),
        "sql.NullBool" => return "*bool".to_string(),
        "sql.NullInt64" | "sql.NullInt32" | "sql.NullInt16" => {
            let t = raw.trim_start_matches("sql.Null");
            return format!("*{}", t.to_lowercase());
        }
        "sql.NullByte" => return "*byte".to_string(),
        "sql.NullFloat64" => return "*float64".to_string(),
        "sql.RawBytes" => return "[]byte".to_string(),
        "time.Time" => return "string".to_string(),
        "time.Duration" => return "int64".to_string(),
        "json.RawMessage" => return "json.RawMessage".to_string(),
        "json.Number" => return "string".to_string(),
        "gorm.DeletedAt" => return "*string".to_string(),
        "datatypes.JSON" | "datatypes.JSONB" => return "object".to_string(),
        _ => {}
    }
    if let Some(rest) = raw.strip_prefix("pgtype.") {
        if let Some(base) = pgtype_base(rest) {
            return with_pointer(base.to_string(), true);
        }
    }
    if let Some(rest) = raw.strip_prefix("null.") {
        if let Some(mapped) = null_pkg_type(rest) {
            return mapped;
        }
    }
    if let Some((pkg, name)) = raw.rsplit_once('.') {
        if name == "NullUUID" && pkg.to_lowercase().contains("uuid") {
            return "*string".to_string();
        }
        if name == "UUID" && pkg.to_lowercase().contains("uuid") {
            return "string".to_string();
        }
        if let Some(base) = pgtype_base(name) {
            let pkg_last = pkg.rsplit('.').next().unwrap_or(pkg);
            if pkg_last == "pgtype" {
                return with_pointer(base.to_string(), true);
            }
        }
    }
    raw.to_string()
}

fn pgtype_base(name: &str) -> Option<&'static str> {
    match name {
        "Text" | "Varchar" | "Bpchar" | "Name" | "UUID" | "Date" | "Timestamp" | "Timestamptz"
        | "Time" | "Timetz" | "Interval" | "Inet" | "CIDR" | "MACAddr" | "TSVector" | "XML" => {
            Some("string")
        }
        "Bool" => Some("bool"),
        "Int2" => Some("int16"),
        "Int4" => Some("int32"),
        "Int8" => Some("int64"),
        "Float4" => Some("float32"),
        "Float8" | "Numeric" => Some("float64"),
        "Bytea" => Some("[]byte"),
        "JSON" | "JSONB" => Some("object"),
        _ => None,
    }
}

fn null_pkg_type(name: &str) -> Option<String> {
    match name {
        "String" | "Time" => Some("*string".to_string()),
        "Bool" => Some("*bool".to_string()),
        "Int" | "Int64" => Some("*int64".to_string()),
        "Int32" => Some("*int32".to_string()),
        "Float64" => Some("*float64".to_string()),
        _ => None,
    }
}
