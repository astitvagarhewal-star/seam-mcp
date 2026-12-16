//! Python extractor: FastAPI/Flask route decorators (producers), Pydantic
//! `BaseModel` classes (JSON field producers), `os.environ` / `os.getenv` reads
//! (consumers), and inline SQL strings (consumers).

use crate::extract::sql;
use crate::extract::util::{line_of, run_query, text_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{apply_rename_all, normalize_route_path, ContractNode, NodeKind};
use crate::lazy_re::{group, group_start, LazyRe};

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
    for cap in RE_CLASS.captures_iter(text) {
        let bases = group(&cap, 2);
        if !(bases.contains("BaseModel")
            || bases.contains("TypedDict")
            || bases.contains("SQLModel")
            || has_dataclass_decorator(text, group_start(&cap, 0)))
        {
            continue;
        }
        let cname = group(&cap, 1);
        let body = group(&cap, 3);
        let line = line_of(text, group_start(&cap, 0));
        let rename_all = RE_ALIAS_GENERATOR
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
            .map(str::to_string);
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "python",
            file,
            line,
            cname.to_string(),
            "class".to_string(),
            String::new(),
        ));
        for f in RE_FIELD.captures_iter(body) {
            let field_line = line_of(text, group_start(&cap, 3) + group_start(&f, 0));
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
            let wire = alias.unwrap_or_else(|| match &rename_all {
                Some(style) => apply_rename_all(field_name, style),
                None => field_name.to_string(),
            });
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "python",
                file,
                field_line,
                format!("{cname}.{wire}"),
                cname.to_string(),
                ty,
            ));
        }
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
}
