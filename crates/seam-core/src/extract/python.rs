//! Python extractor: FastAPI/Flask route decorators (producers), Pydantic
//! `BaseModel` classes (JSON field producers), `os.environ` / `os.getenv` reads
//! (consumers), and inline SQL strings (consumers).

use crate::extract::sql;
use crate::extract::util::{line_of, run_query, text_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{apply_rename_all, normalize_route_path, ContractNode, NodeKind};
use crate::lazy_re::{group, group_start, LazyRe};
use std::collections::HashSet;

static RE_CLASS: LazyRe =
    LazyRe::new(r#"(?s)class\s+([A-Za-z_]\w*)\s*(?:\(([^)]*)\))?\s*:\s*\n((?:[ \t]+[^\n]*\n?)+)"#);
static RE_FIELD: LazyRe = LazyRe::new(r#"(?m)^\s*([a-z_]\w*)\s*:\s*([A-Za-z_][^\n#]*)"#);
static RE_ENV_SUB: LazyRe = LazyRe::new(r#"os\.environ\[\s*["']([A-Za-z_]\w*)["']\s*\]"#);
static RE_ENV_GET: LazyRe = LazyRe::new(r#"os\.environ\.get\(\s*["']([A-Za-z_]\w*)["']"#);
static RE_GETENV: LazyRe = LazyRe::new(r#"os\.getenv\(\s*["']([A-Za-z_]\w*)["']"#);
static RE_ROUTE_METHODS: LazyRe = LazyRe::new(r#"(?is)methods\s*=\s*[\[\(]([^\]\)]*)[\]\)]"#);
static RE_QUOTED_WORD: LazyRe = LazyRe::new(r#"["'](\w+)["']"#);
static RE_SERIALIZATION_ALIAS: LazyRe =
    LazyRe::new(r#"(?:serialization_)?alias\s*=\s*["']([^"']+)["']"#);
static RE_ALIAS_GENERATOR: LazyRe =
    LazyRe::new(r#"alias_generator\s*=\s*(?:pydantic\.)?(to_[a-z]+)"#);
static RE_ORM_TABLE_NAME: LazyRe =
    LazyRe::new(r#"(?:__tablename__|db_table)\s*=\s*["']([A-Za-z_][A-Za-z0-9_]*)["']"#);
static RE_ORM_TORTOISE_TABLE: LazyRe =
    LazyRe::new(r#"(?m)^[ \t]+table\s*=\s*["']([A-Za-z_][A-Za-z0-9_]*)["']"#);

const HTTP_METHODS: [&str; 8] = [
    "get", "post", "put", "delete", "patch", "head", "options", "trace",
];

/// Extractor for `.py` files.
pub struct PythonExtractor;

impl ContractExtractor for PythonExtractor {
    fn lang(&self) -> Lang {
        Lang::Python
    }

    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>) {
        extract(file, text, out)
    }
}

/// Strip python string prefixes (r/b/f/u) and quotes, incl. triple-quoted.
fn strip_py_string(s: &str) -> String {
    let t = s.trim();
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1; // prefix letters
    }
    let q = &t[i..];
    if let Some(rest) = q.strip_prefix("\"\"\"").or_else(|| q.strip_prefix("'''")) {
        rest.strip_suffix("\"\"\"")
            .or_else(|| rest.strip_suffix("'''"))
            .unwrap_or(rest)
            .to_string()
    } else {
        q.trim_matches('"').trim_matches('\'').to_string()
    }
}

/// Whether the `class` at `class_start` is immediately preceded by a
/// `@dataclass` / `@dataclasses.dataclass` decorator line.
struct PyClass {
    name: String,
    bases: Vec<String>,
    body: String,
    body_start: usize,
    line: u32,
    rename_all: Option<String>,
    is_root: bool,
}

/// Split a base-class list (`Base, Generic[T], pydantic.BaseModel`) into bare
/// class names, dropping generic parameters and module qualifiers.
fn base_names(raw: &str) -> Vec<String> {
    raw.split(',')
        .filter_map(|part| {
            let head = part.split('[').next().unwrap_or("").trim();
            let name = head.rsplit('.').next().unwrap_or(head).trim();
            (!name.is_empty()).then(|| name.to_string())
        })
        .collect()
}

/// Walk local base classes breadth-first, stopping on cycles.
fn collect_base_chain(
    class_name: &str,
    classes: &[PyClass],
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let Some(class) = classes.iter().find(|c| c.name == class_name) else {
        return;
    };
    for base in &class.bases {
        if !seen.insert(base.clone()) {
            continue;
        }
        if classes.iter().any(|c| &c.name == base) {
            out.push(base.clone());
            collect_base_chain(base, classes, out, seen);
        }
    }
}

fn emit_py_fields(
    file: &str,
    owner: &str,
    class: &PyClass,
    text: &str,
    ignores: &IgnoreLines,
    emitted: &mut HashSet<String>,
    out: &mut Vec<ContractNode>,
) {
    for f in RE_FIELD.captures_iter(&class.body) {
        let field_line = line_of(text, class.body_start + group_start(&f, 0));
        if ignores.is_ignored(field_line) {
            continue;
        }
        let field_name = group(&f, 1);
        let rest = group(&f, 2).trim();
        let (annotation, _default) = split_field_default(rest);
        let ty = annotation.trim().to_string();
        let alias = RE_SERIALIZATION_ALIAS
            .captures_iter(rest)
            .last()
            .map(|c| group(c, 1).to_string());
        let wire = alias.unwrap_or_else(|| match &class.rename_all {
            Some(style) => apply_rename_all(field_name, style),
            None => field_name.to_string(),
        });
        if !emitted.insert(wire.clone()) {
            continue;
        }
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "python",
            file,
            field_line,
            format!("{owner}.{wire}"),
            owner.to_string(),
            ty,
        ));
    }
}

fn has_dataclass_decorator(text: &str, class_start: usize) -> bool {
    for line in text[..class_start].lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        return trimmed.starts_with("@dataclass") || trimmed.starts_with("@dataclasses.dataclass");
    }
    false
}

/// Split a Python field annotation line into `(annotation, default)` at the
/// first top-level `=` (ignoring `=` inside `Field(...)` brackets).
fn split_field_default(rest: &str) -> (&str, &str) {
    let mut depth = 0i32;
    for (i, c) in rest.char_indices() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth -= 1,
            '=' if depth <= 0 => return (&rest[..i], &rest[i + 1..]),
            _ => {}
        }
    }
    (rest, "")
}

pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let language: tree_sitter::Language = tree_sitter_python::LANGUAGE.into();
    let Some(tree) = crate::extract::util::parse(&language, text) else {
        return;
    };
    let root = tree.root_node();
    let bytes = text.as_bytes();

    // @app.get("/api/orders/{id}") / @router.post(...) / @app.route("/x", methods=["POST"])
    run_query(&language, root, bytes, "(decorated_definition) @d", |d| {
        let mut cursor = d.walk();
        for child in d.children(&mut cursor) {
            if child.kind() != "decorator" {
                continue;
            }
            let Some(call) = child.named_child(0) else {
                continue;
            };
            if !matches!(call.kind(), "call" | "call_expression") {
                continue;
            }
            let Some(fn_node) = call.child_by_field_name("function") else {
                continue;
            };
            if !matches!(fn_node.kind(), "attribute" | "attribute_expression") {
                continue;
            }
            let attr = fn_node
                .child_by_field_name("attribute")
                .map(|n| text_of(n, bytes).to_lowercase())
                .unwrap_or_default();
            let Some(args) = call.child_by_field_name("arguments") else {
                continue;
            };
            let args_text = text_of(args, bytes);
            let mut ac = args.walk();
            let mut children = args.children(&mut ac);
            let Some(path) = children
                .find(|c| c.kind() == "string")
                .and_then(|c| c.utf8_text(bytes).ok())
                .map(|s| s.trim_matches('"').trim_matches('\'').to_string())
            else {
                continue;
            };
            let methods: Vec<String> = if HTTP_METHODS.contains(&attr.as_str()) {
                vec![attr.clone()]
            } else if attr == "route" {
                let listed: Vec<String> = RE_ROUTE_METHODS
                    .captures(&args_text)
                    .map(|c| {
                        RE_QUOTED_WORD
                            .captures_iter(group(&c, 1))
                            .into_iter()
                            .map(|w| group(&w, 1).to_lowercase())
                            .collect()
                    })
                    .unwrap_or_default();
                if listed.is_empty() {
                    vec!["get".to_string()]
                } else {
                    listed
                }
            } else {
                continue;
            };
            let segs = normalize_route_path(&path);
            for method in methods {
                out.push(ContractNode::new(
                    NodeKind::Route,
                    "python",
                    file,
                    child.start_position().row as u32 + 1,
                    format!("{} /{}", method.to_uppercase(), segs.join("/")),
                    method,
                    path.clone(),
                ));
            }
        }
    });

    // SQL string literals (incl. triple-quoted)
    run_query(&language, root, bytes, "(string) @s", |n| {
        if let Ok(s) = n.utf8_text(bytes) {
            let inner = strip_py_string(s);
            if sql::looks_like_sql(&inner) {
                sql::push_sql_string_refs(
                    file,
                    "python",
                    text,
                    n.start_position().row as u32 + 1,
                    &inner,
                    out,
                );
            }
        }
    });

    // Pydantic models / TypedDicts / dataclasses: class Order(...): ... field: Type lines
    let ignores = IgnoreLines::parse(text);
    let classes: Vec<PyClass> = RE_CLASS
        .captures_iter(text)
        .into_iter()
        .map(|cap| {
            let body = group(&cap, 3);
            PyClass {
                name: group(&cap, 1).to_string(),
                bases: base_names(group(&cap, 2)),
                body: body.to_string(),
                body_start: group_start(&cap, 3),
                line: line_of(text, group_start(&cap, 0)),
                rename_all: RE_ALIAS_GENERATOR
                    .captures(body)
                    .map(|c| match group(&c, 1) {
                        "to_camel" => "camelCase",
                        "to_pascal" => "PascalCase",
                        "to_snake" => "snake_case",
                        "to_kebab" => "kebab-case",
                        "to_lower" => "lowercase",
                        "to_upper" => "UPPERCASE",
                        _ => "",
                    })
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                is_root: group(&cap, 2).contains("BaseModel")
                    || group(&cap, 2).contains("TypedDict")
                    || group(&cap, 2).contains("SQLModel")
                    || has_dataclass_decorator(text, group_start(&cap, 0)),
            }
        })
        .collect();

    // A subclass of a local model is a model too, even when it does not repeat
    // `BaseModel` in its own base list.
    let model_names: HashSet<String> = {
        let mut names: HashSet<String> = classes
            .iter()
            .filter(|c| c.is_root)
            .map(|c| c.name.clone())
            .collect();
        loop {
            let mut grew = false;
            for c in &classes {
                if !names.contains(&c.name) && c.bases.iter().any(|b| names.contains(b)) {
                    names.insert(c.name.clone());
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        names
    };

    for c in &classes {
        if !model_names.contains(&c.name) {
            continue;
        }
        let mut emitted: HashSet<String> = HashSet::new();
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "python",
            file,
            c.line,
            c.name.clone(),
            "class".to_string(),
            String::new(),
        ));
        let mut chain = Vec::new();
        collect_base_chain(&c.name, &classes, &mut chain, &mut HashSet::new());
        for base in chain {
            if let Some(b) = classes.iter().find(|x| x.name == base) {
                emit_py_fields(file, &c.name, b, text, &ignores, &mut emitted, out);
            }
        }
        emit_py_fields(file, &c.name, c, text, &ignores, &mut emitted, out);
    }

    // env reads: os.environ["X"], os.environ.get("X"), os.getenv("X")
    for re in [&RE_ENV_SUB, &RE_ENV_GET, &RE_GETENV] {
        for cap in re.captures_iter(text) {
            out.push(ContractNode::new(
                NodeKind::EnvRead,
                "python",
                file,
                line_of(text, group_start(&cap, 0)),
                group(&cap, 1).to_string(),
                "os.environ".to_string(),
                String::new(),
            ));
        }
    }

    extract_orm_models(file, text, &language, root, out);
}

// ---------------------------------------------------------------------------
// SQLAlchemy 2.0 / legacy, Django ORM, and Tortoise ORM models
// ---------------------------------------------------------------------------

struct OrmField {
    column: String,
    detail: String,
    line: u32,
    end_line: u32,
}

fn extract_orm_models(
    file: &str,
    text: &str,
    language: &tree_sitter::Language,
    root: tree_sitter::Node,
    out: &mut Vec<ContractNode>,
) {
    let bytes = text.as_bytes();
    let ignores = IgnoreLines::parse(text);
    run_query(language, root, bytes, "(class_definition) @c", |class| {
        let Some(name_node) = class.child_by_field_name("name") else {
            return;
        };
        let class_name = text_of(name_node, bytes);
        let Some(body) = class.child_by_field_name("body") else {
            return;
        };
        // Start the body slice at the beginning of the body's first line so
        // indentation-based splitting sees the real leading whitespace.
        let body_start_line_byte = text[..body.start_byte()]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        if body_start_line_byte >= body.end_byte() {
            return;
        }
        let body_text = &text[body_start_line_byte..body.end_byte()];
        let first_row = body.start_position().row as u32 + 1;
        let lines: Vec<&str> = body_text.split('\n').collect();
        let base_indent = lines
            .iter()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').count())
            .unwrap_or(0);

        let mut fields: Vec<OrmField> = Vec::new();
        let mut current = String::new();
        let mut depth = 0i32;
        let mut stmt_start_line = first_row;
        let mut continuation;
        for (idx, raw_line) in lines.iter().enumerate() {
            let line = raw_line.trim_end_matches('\r');
            let clean = py_strip_comment(line);
            if current.is_empty() {
                let trimmed = clean.trim();
                if trimmed.is_empty() || trimmed.starts_with('@') {
                    continue;
                }
                let indent = clean
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .count();
                if indent != base_indent {
                    continue;
                }
                if trimmed.starts_with("class ")
                    || trimmed.starts_with("def ")
                    || trimmed.starts_with("async def ")
                {
                    continue;
                }
                stmt_start_line = first_row + idx as u32;
                current.push_str(clean.trim_start());
                depth = py_paren_delta(clean);
                continuation = clean.trim_end().ends_with('\\');
            } else {
                current.push('\n');
                current.push_str(clean.trim());
                depth += py_paren_delta(clean);
                continuation = clean.trim_end().ends_with('\\');
            }
            if depth <= 0 && !continuation {
                let stmt = std::mem::take(&mut current);
                depth = 0;
                let end_line = first_row + idx as u32;
                if let Some(field) = parse_orm_field(&stmt, stmt_start_line, end_line) {
                    fields.push(field);
                }
            }
        }
        if !fields.is_empty() {
            let table = RE_ORM_TABLE_NAME
                .captures(body_text)
                .map(|c| group(&c, 1).to_lowercase())
                .or_else(|| {
                    RE_ORM_TORTOISE_TABLE
                        .captures(body_text)
                        .map(|c| group(&c, 1).to_lowercase())
                })
                .unwrap_or_else(|| class_name.to_lowercase());
            for field in fields {
                if ignores.is_ignored(field.line) || ignores.is_ignored(field.end_line) {
                    continue;
                }
                out.push(ContractNode::new(
                    NodeKind::Column,
                    "python",
                    file,
                    field.line,
                    format!("{table}.{}", field.column),
                    "present".to_string(),
                    field.detail,
                ));
            }
        }
    });
}

fn py_strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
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
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'#' => return &line[..i],
            _ => i += 1,
        }
    }
    line
}

fn py_paren_delta(s: &str) -> i32 {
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
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    depth
}

fn py_find_top_level(s: &str, needle: u8) -> Option<usize> {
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
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            _ if depth <= 0 && b == needle => return Some(i),
            _ => i += 1,
        }
    }
    None
}

fn py_split_top_level(s: &str, delim: u8) -> Vec<String> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut start = 0usize;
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
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            _ if depth <= 0 && b == delim => {
                parts.push(s[start..i].trim().to_string());
                start = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    parts.push(s[start..].trim().to_string());
    parts.retain(|p| !p.is_empty());
    parts
}

fn py_call_parts(expr: &str) -> Option<(String, String)> {
    let t = expr.trim();
    let open = t.find('(')?;
    let path = t[..open].trim();
    if path.is_empty()
        || !path
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        return None;
    }
    let bytes = t.as_bytes();
    let mut depth = 0i32;
    let mut i = open;
    let mut quote: Option<u8> = None;
    let mut close = None;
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
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    let close = close?;
    if !t[close + 1..].trim().is_empty() {
        return None;
    }
    Some((path.to_string(), t[open + 1..close].to_string()))
}

fn py_kwarg(args: &str, key: &str) -> Option<String> {
    for part in py_split_top_level(args, b',') {
        if let Some(eq) = py_find_top_level(&part, b'=') {
            if part[..eq].trim() == key {
                return Some(part[eq + 1..].trim().to_string());
            }
        }
    }
    None
}

fn py_arg_bool(args: &str, key: &str) -> Option<bool> {
    let v = py_kwarg(args, key)?;
    match v.trim() {
        "True" | "true" => Some(true),
        "False" | "false" => Some(false),
        _ => None,
    }
}

fn py_arg_string(args: &str, key: &str) -> Option<String> {
    let v = py_kwarg(args, key)?;
    py_string_literal_value(&v)
}

fn py_string_literal_value(token: &str) -> Option<String> {
    let t = token.trim();
    let mut saw_prefix = false;
    let mut quote_at = None;
    for (i, c) in t.char_indices() {
        if c == '"' || c == '\'' {
            quote_at = Some(i);
            break;
        }
        if c.is_ascii_alphabetic() && matches!(c, 'r' | 'b' | 'f' | 'u') {
            saw_prefix = true;
            continue;
        }
        return None;
    }
    let _ = saw_prefix;
    let idx = quote_at?;
    if idx > 2 {
        return None;
    }
    Some(strip_py_string(t))
}

fn py_annotations_split_union(t: &str) -> Vec<String> {
    py_split_top_level(t, b'|')
}

fn normalize_python_annotation(ann: &str) -> (String, bool) {
    let mut t = ann.trim().to_string();
    let mut nullable = false;
    loop {
        let mut changed = false;
        for prefix in [
            "Mapped[",
            "mapped[",
            "sqlalchemy.orm.Mapped[",
            "typing.Mapped[",
            "Optional[",
            "typing.Optional[",
        ] {
            if let Some(inner) = t
                .strip_prefix(prefix)
                .and_then(|x| x.strip_suffix(']'))
                .map(|x| x.trim().to_string())
            {
                if prefix.contains("Optional") {
                    nullable = true;
                }
                t = inner;
                changed = true;
                break;
            }
        }
        if changed {
            continue;
        }
        for prefix in ["Union[", "typing.Union["] {
            if let Some(inner) = t
                .strip_prefix(prefix)
                .and_then(|x| x.strip_suffix(']'))
                .map(|x| x.to_string())
            {
                let args = py_split_top_level(&inner, b',');
                if args.iter().any(|a| matches!(a.trim(), "None" | "NoneType")) {
                    nullable = true;
                }
                if let Some(first) = args
                    .iter()
                    .find(|a| !matches!(a.trim(), "None" | "NoneType") && !a.trim().is_empty())
                {
                    t = first.trim().to_string();
                    changed = true;
                    break;
                }
            }
        }
        if changed {
            continue;
        }
        for prefix in ["Annotated[", "typing.Annotated["] {
            if let Some(inner) = t
                .strip_prefix(prefix)
                .and_then(|x| x.strip_suffix(']'))
                .map(|x| x.to_string())
            {
                if let Some(first) = py_split_top_level(&inner, b',').first() {
                    t = first.trim().to_string();
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let parts = py_annotations_split_union(&t);
    if parts.len() > 1 {
        if parts
            .iter()
            .any(|p| matches!(p.trim(), "None" | "NoneType"))
        {
            nullable = true;
        }
        if let Some(first) = parts
            .iter()
            .find(|p| !matches!(p.trim(), "None" | "NoneType") && !p.trim().is_empty())
        {
            t = first.trim().to_string();
        }
    }
    (map_python_type(&t), nullable)
}

fn map_python_type(raw: &str) -> String {
    let t = raw.trim();
    let root = t.split('[').next().unwrap_or(t).trim();
    let last = root.rsplit('.').next().unwrap_or(root).trim();
    match last {
        "list" | "List" | "Sequence" | "Iterable" | "Set" | "set" | "Tuple" | "tuple" => {
            "list".to_string()
        }
        "dict" | "Dict" | "Mapping" | "MutableMapping" => "dict".to_string(),
        "str" | "string" | "String" | "Text" | "TEXT" | "VARCHAR" | "varchar" => "str".to_string(),
        "int" | "integer" | "Integer" | "INTEGER" | "BigInteger" | "SmallInteger" => {
            "int".to_string()
        }
        "float" | "Float" | "FLOAT" | "Decimal" | "Numeric" | "NUMERIC" | "decimal" => {
            "float".to_string()
        }
        "bool" | "boolean" | "Boolean" | "BOOLEAN" => "bool".to_string(),
        "datetime" | "DateTime" | "TIMESTAMP" | "TIMESTAMPTZ" => "datetime".to_string(),
        "date" | "Date" | "DATE" => "date".to_string(),
        "time" | "Time" | "TIME" => "time".to_string(),
        "UUID" | "Uuid" | "uuid" => "UUID".to_string(),
        "JSON" | "JSONB" | "Json" | "json" => "dict".to_string(),
        "bytes" | "bytearray" | "LargeBinary" | "BYTEA" => "str".to_string(),
        "Any" | "object" | "unknown" => "unknown".to_string(),
        other => other.to_string(),
    }
}

fn map_sqlalchemy_type(name: &str) -> Option<&'static str> {
    match name {
        "Integer" | "INTEGER" | "int" | "int4" | "BigInteger" | "BIGINT" | "bigint" | "int8"
        | "SmallInteger" | "SMALLINT" | "smallint" | "int2" => Some("int"),
        "String" | "VARCHAR" | "varchar" | "CHAR" | "char" | "Text" | "TEXT" | "text"
        | "Unicode" | "UnicodeText" | "CITEXT" | "LargeBinary" | "BYTEA" | "Enum" => Some("str"),
        "Boolean" | "BOOLEAN" | "bool" => Some("bool"),
        "DateTime" | "TIMESTAMP" | "datetime" | "TIMESTAMPTZ" => Some("datetime"),
        "Date" | "DATE" | "date" => Some("date"),
        "Time" | "TIME" | "time" => Some("time"),
        "UUID" | "Uuid" | "uuid" => Some("UUID"),
        "JSON" | "JSONB" | "json" | "jsonb" => Some("dict"),
        "Float" | "FLOAT" | "float" | "REAL" | "Numeric" | "NUMERIC" | "numeric" | "DECIMAL"
        | "Decimal" | "decimal" => Some("float"),
        "ARRAY" => Some("list"),
        _ => None,
    }
}

fn sqlalchemy_type_from_args(args: &str) -> Option<String> {
    for part in py_split_top_level(args, b',') {
        let p = part.trim();
        if p.is_empty() || py_find_top_level(p, b'=').is_some() {
            continue;
        }
        if py_string_literal_value(p).is_some() {
            continue;
        }
        if p.starts_with('*') {
            continue;
        }
        let root = p.split('(').next().unwrap_or(p).trim();
        let last = root.rsplit('.').next().unwrap_or(root).trim();
        if let Some(mapped) = map_sqlalchemy_type(last) {
            return Some(mapped.to_string());
        }
    }
    None
}

fn is_django_or_tortoise_field(path: &str, last: &str) -> bool {
    const KNOWN: [&str; 38] = [
        "CharField",
        "TextField",
        "EmailField",
        "URLField",
        "SlugField",
        "FileField",
        "ImageField",
        "FilePathField",
        "BinaryField",
        "IntegerField",
        "BigIntegerField",
        "SmallIntegerField",
        "PositiveIntegerField",
        "PositiveSmallIntegerField",
        "PositiveBigIntegerField",
        "AutoField",
        "BigAutoField",
        "SmallAutoField",
        "IntField",
        "BigIntField",
        "SmallIntField",
        "FloatField",
        "DecimalField",
        "BooleanField",
        "DateTimeField",
        "DatetimeField",
        "DateField",
        "TimeField",
        "UUIDField",
        "JSONField",
        "ArrayField",
        "ForeignKey",
        "OneToOneField",
        "ForeignKeyField",
        "OneToOneFieldInstance",
        "ForeignKeyFieldInstance",
        "EnumField",
        "CharEnumField",
    ];
    if KNOWN.contains(&last) {
        return true;
    }
    let qualified = path
        .split('.')
        .any(|seg| seg == "models" || seg == "fields");
    qualified && last.ends_with("Field")
}

fn django_field_type(last: &str) -> Option<&'static str> {
    match last {
        "CharField" | "TextField" | "EmailField" | "URLField" | "SlugField" | "FileField"
        | "ImageField" | "FilePathField" | "BinaryField" | "EnumField" | "CharEnumField" => {
            Some("str")
        }
        "IntegerField"
        | "BigIntegerField"
        | "SmallIntegerField"
        | "PositiveIntegerField"
        | "PositiveSmallIntegerField"
        | "PositiveBigIntegerField"
        | "AutoField"
        | "BigAutoField"
        | "SmallAutoField"
        | "IntField"
        | "BigIntField"
        | "SmallIntField" => Some("int"),
        "FloatField" | "DecimalField" => Some("float"),
        "BooleanField" => Some("bool"),
        "DateTimeField" | "DatetimeField" => Some("datetime"),
        "DateField" => Some("date"),
        "TimeField" => Some("time"),
        "UUIDField" => Some("UUID"),
        "JSONField" => Some("dict"),
        "ArrayField" => Some("list"),
        "ForeignKey"
        | "OneToOneField"
        | "ForeignKeyField"
        | "OneToOneFieldInstance"
        | "ForeignKeyFieldInstance" => Some("int"),
        _ => None,
    }
}

fn parse_orm_field(stmt: &str, line: u32, end_line: u32) -> Option<OrmField> {
    let stmt = stmt.trim();
    if stmt.is_empty() {
        return None;
    }
    let eq = py_find_top_level(stmt, b'=')?;
    // Reject comparison/compound assignment operators around the `=`.
    let bytes = stmt.as_bytes();
    if matches!(
        bytes.get(eq.wrapping_sub(1)),
        Some(b'=' | b'!' | b'<' | b'>' | b':')
    ) {
        return None;
    }
    if matches!(bytes.get(eq + 1), Some(b'=')) {
        return None;
    }
    let lhs = stmt[..eq].trim();
    let rhs = stmt[eq + 1..].trim();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    let (name_part, annotation) = match py_find_top_level(lhs, b':') {
        Some(colon) => (
            lhs[..colon].trim(),
            Some(lhs[colon + 1..].trim().to_string()),
        ),
        None => (lhs, None),
    };
    let attr = name_part.trim();
    if attr.is_empty()
        || attr.starts_with("__")
        || attr == "Meta"
        || attr == "model_config"
        || !attr.chars().all(|c| c.is_alphanumeric() || c == '_')
        || !attr
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
    {
        return None;
    }
    let (path, args) = py_call_parts(rhs)?;
    let last = path.rsplit('.').next().unwrap_or(path.as_str());

    if last == "Column" || last == "mapped_column" {
        let explicit_type = sqlalchemy_type_from_args(&args);
        let (ann_type, ann_nullable) = annotation
            .as_deref()
            .map(normalize_python_annotation)
            .unwrap_or_else(|| ("unknown".to_string(), false));
        let base = explicit_type.unwrap_or(ann_type);
        let is_mapped = last == "mapped_column"
            || annotation
                .as_deref()
                .is_some_and(|a| a.contains("Mapped") || a.trim_start().starts_with("Mapped"));
        let explicit_nullable = py_arg_bool(&args, "nullable");
        let primary_key = py_arg_bool(&args, "primary_key") == Some(true)
            || py_arg_bool(&args, "pk") == Some(true);
        let default_nullable = if is_mapped && annotation.is_some() {
            ann_nullable
        } else {
            true
        };
        let mut nullable = explicit_nullable.unwrap_or(default_nullable);
        if primary_key && explicit_nullable.is_none() {
            nullable = false;
        }
        let column = sqlalchemy_type_from_args(&args)
            .is_some()
            .then(|| {
                py_split_top_level(&args, b',')
                    .into_iter()
                    .next()
                    .and_then(|first| py_string_literal_value(&first))
            })
            .flatten()
            .unwrap_or_else(|| attr.to_string())
            .to_lowercase();
        let detail = if base.is_empty() || base == "unknown" {
            if nullable {
                "unknown | null".to_string()
            } else {
                "unknown".to_string()
            }
        } else if nullable {
            format!("{base} | null")
        } else {
            base
        };
        return Some(OrmField {
            column,
            detail,
            line,
            end_line,
        });
    }

    if last == "relationship" || last == "ManyToManyField" || last == "ManyToManyFieldInstance" {
        return None;
    }
    if !is_django_or_tortoise_field(&path, last) {
        return None;
    }
    let base = django_field_type(last)?;
    let mut column = py_arg_string(&args, "db_column")
        .or_else(|| py_arg_string(&args, "source_field"))
        .unwrap_or_else(|| {
            if matches!(
                last,
                "ForeignKey"
                    | "OneToOneField"
                    | "ForeignKeyField"
                    | "ForeignKeyFieldInstance"
                    | "OneToOneFieldInstance"
            ) {
                format!("{attr}_id")
            } else {
                attr.to_string()
            }
        })
        .to_lowercase();
    if column.is_empty() {
        column = attr.to_lowercase();
    }
    let primary_key =
        py_arg_bool(&args, "primary_key") == Some(true) || py_arg_bool(&args, "pk") == Some(true);
    let nullable = if primary_key {
        false
    } else {
        py_arg_bool(&args, "null").unwrap_or(false)
    };
    // `blank=True` is recognized (validation-only, not DB nullable).
    let _ = py_arg_bool(&args, "blank");
    let detail = if nullable {
        format!("{base} | null")
    } else {
        base.to_string()
    };
    Some(OrmField {
        column,
        detail,
        line,
        end_line,
    })
}
