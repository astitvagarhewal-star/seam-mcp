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
/// `export const UserSchema = ...` / `const CreateOrder = ...` declarations
/// that may initialize a Zod or Valibot runtime schema.
static RE_RUNTIME_DECL: LazyRe =
    LazyRe::new(r"(?m)^[ \t]*(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*");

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
    extract_runtime_schemas(file, text, lang_str, out);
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

// ---------------------------------------------------------------------------
// Zod / Valibot runtime schemas
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct RuntimeField {
    name: String,
    detail: String,
    line: u32,
}

struct RuntimeSchema {
    brand: &'static str,
    fields: Vec<RuntimeField>,
}

struct CallArgs {
    start: usize,
    end: usize,
    after: usize,
}

/// Extract `z.object({...})` / `v.object({...})` schemas assigned to a const.
/// Fields become `SchemaName.field` JSON nodes; the schema node itself carries
/// the `zod` / `valibot` brand as its shape.
fn extract_runtime_schemas(file: &str, text: &str, lang: &str, out: &mut Vec<ContractNode>) {
    let ignores = IgnoreLines::parse(text);
    let mut known: std::collections::HashMap<String, Vec<RuntimeField>> =
        std::collections::HashMap::new();
    for cap in RE_RUNTIME_DECL.captures_iter(text) {
        let Some(whole) = cap.get(0) else {
            continue;
        };
        let name = group(&cap, 1).to_string();
        let line = line_of(text, whole.start());
        if ignores.is_ignored(line) {
            continue;
        }
        let Some(schema) = parse_runtime_schema(text, whole.end(), &ignores, &known) else {
            continue;
        };
        out.push(ContractNode::new(
            NodeKind::JsonField,
            lang,
            file,
            line,
            name.clone(),
            schema.brand.to_string(),
            String::new(),
        ));
        for field in &schema.fields {
            if ignores.is_ignored(field.line) {
                continue;
            }
            out.push(ContractNode::new(
                NodeKind::JsonField,
                lang,
                file,
                field.line,
                format!("{name}.{}", field.name),
                name.clone(),
                field.detail.clone(),
            ));
        }
        known.insert(name, schema.fields);
    }
}

/// Parse a schema expression starting at `pos` (just after the `=`). Returns
/// `None` for ordinary values, so non-validator declarations stay untouched.
fn parse_runtime_schema(
    text: &str,
    pos: usize,
    ignores: &IgnoreLines,
    known: &std::collections::HashMap<String, Vec<RuntimeField>>,
) -> Option<RuntimeSchema> {
    let (path, after_path) = read_callee_path(text, pos)?;
    let brand = if path.starts_with("z.") {
        "zod"
    } else if path.starts_with("v.") {
        "valibot"
    } else {
        return None;
    };
    let call = read_call(text, after_path)?;
    let mut schema = match path.as_str() {
        "z.object" | "z.strictObject" | "z.looseObject" | "v.object" | "v.strictObject"
        | "v.looseObject" => {
            let open = skip_insignificant(text, call.start);
            let fields = parse_object_fields(text, open, ignores)?;
            RuntimeSchema { brand, fields }
        }
        "v.pipe" => {
            let ranges = split_ranges(text, call.start, call.end);
            let (start, _) = *ranges.first()?;
            let mut schema = parse_runtime_schema(text, start, ignores, known)?;
            for (start, end) in ranges.iter().skip(1) {
                if has_null_modifier(&text[*start..*end]) {
                    mark_all_optional(&mut schema.fields);
                }
            }
            schema
        }
        "v.partial" => {
            let (start, _) = *split_ranges(text, call.start, call.end).first()?;
            let mut schema = parse_runtime_schema(text, start, ignores, known)?;
            mark_all_optional(&mut schema.fields);
            schema
        }
        "v.pick" | "v.omit" => {
            let ranges = split_ranges(text, call.start, call.end);
            let (start, _) = *ranges.first()?;
            let mut schema = parse_runtime_schema(text, start, ignores, known)?;
            if let Some((start, _)) = ranges.get(1) {
                let keys = keys_in_expr(text, *start);
                if !keys.is_empty() {
                    if path == "v.pick" {
                        schema.fields.retain(|field| keys.contains(&field.name));
                    } else {
                        schema.fields.retain(|field| !keys.contains(&field.name));
                    }
                }
            }
            schema
        }
        _ => return None,
    };
    apply_runtime_chain(text, call.after, &mut schema, ignores, known);
    Some(schema)
}

/// Apply Zod chain operations (`.extend`, `.merge`, `.pick`, `.omit`,
/// `.partial`) and ignore type-level modifiers that do not change the field
/// set.
fn apply_runtime_chain(
    text: &str,
    mut pos: usize,
    schema: &mut RuntimeSchema,
    ignores: &IgnoreLines,
    known: &std::collections::HashMap<String, Vec<RuntimeField>>,
) {
    loop {
        pos = skip_insignificant(text, pos);
        if text.as_bytes().get(pos) != Some(&b'.') {
            break;
        }
        let Some((member, after_member)) = read_identifier(text, pos + 1) else {
            break;
        };
        pos = after_member;
        let call = read_call(text, pos);
        match member.as_str() {
            "extend" | "merge" => {
                if let Some(call) = &call {
                    let open = skip_insignificant(text, call.start);
                    let extra = if text.as_bytes().get(open) == Some(&b'{') {
                        parse_object_fields(text, open, ignores)
                    } else if let Some(parsed) =
                        parse_runtime_schema(text, open, ignores, known)
                    {
                        Some(parsed.fields)
                    } else {
                        read_identifier(text, open).and_then(|(ident, _)| known.get(&ident).cloned())
                    };
                    if let Some(extra) = extra {
                        merge_fields(&mut schema.fields, extra);
                    }
                }
            }
            "pick" | "omit" => {
                if let Some(call) = &call {
                    let keys = keys_in_expr(text, call.start);
                    if !keys.is_empty() {
                        if member == "pick" {
                            schema.fields.retain(|field| keys.contains(&field.name));
                        } else {
                            schema.fields.retain(|field| !keys.contains(&field.name));
                        }
                    }
                }
            }
            "partial" => mark_all_optional(&mut schema.fields),
            _ => {}
        }
        if let Some(call) = call {
            pos = call.after;
        }
    }
}

fn merge_fields(existing: &mut Vec<RuntimeField>, extra: Vec<RuntimeField>) {
    for field in extra {
        if let Some(slot) = existing.iter_mut().find(|old| old.name == field.name) {
            *slot = field;
        } else {
            existing.push(field);
        }
    }
}

fn mark_all_optional(fields: &mut [RuntimeField]) {
    for field in fields {
        field.detail = with_null(field.detail.clone());
    }
}

fn with_null(detail: String) -> String {
    if detail.split('|').any(|part| part.trim() == "null") {
        detail
    } else {
        format!("{detail} | null")
    }
}

fn has_null_modifier(expr: &str) -> bool {
    [
        "v.optional(",
        "v.nullable(",
        "v.nullish(",
        "v.undefinedable(",
    ]
    .iter()
    .any(|modifier| expr.contains(modifier))
}

/// Parse a `{ key: validator, ... }` object literal into runtime fields.
fn parse_object_fields(
    text: &str,
    open: usize,
    ignores: &IgnoreLines,
) -> Option<Vec<RuntimeField>> {
    if text.as_bytes().get(open) != Some(&b'{') {
        return None;
    }
    let after = find_matching(text, open)?;
    let mut fields = Vec::new();
    for (start, end) in split_ranges(text, open + 1, after - 1) {
        let key_start = skip_insignificant(text, start);
        if key_start >= end {
            continue;
        }
        let Some(colon) = find_top_level_colon(text, key_start, end) else {
            continue;
        };
        let key = text[key_start..colon].trim();
        if key.is_empty() || key.starts_with("...") {
            continue;
        }
        let line = line_of(text, key_start);
        if ignores.is_ignored(line) {
            continue;
        }
        fields.push(RuntimeField {
            name: unquote_key(key),
            detail: classify_validator(&text[colon + 1..end]),
            line,
        });
    }
    Some(fields)
}

/// Normalize a validator expression to the canonical IR type spelling.
fn classify_validator(expr: &str) -> String {
    let expr = expr.trim();
    if expr.is_empty() {
        return "unknown".to_string();
    }
    let Some((path, after_path)) = read_callee_path(expr, 0) else {
        return if is_identifier_path(expr) {
            expr.to_string()
        } else {
            "unknown".to_string()
        };
    };
    let call = read_call(expr, after_path);
    match path.as_str() {
        "v.optional" | "v.nullable" | "v.nullish" | "v.undefinedable" => {
            let inner = call
                .and_then(|call| first_arg_range(expr, &call))
                .map(|(start, end)| classify_validator(&expr[start..end]))
                .unwrap_or_else(|| "unknown".to_string());
            return with_null(inner);
        }
        "v.pipe" => {
            let Some(call) = call else {
                return "unknown".to_string();
            };
            let ranges = split_ranges(expr, call.start, call.end);
            let Some((start, end)) = ranges.first().copied() else {
                return "unknown".to_string();
            };
            let mut detail = classify_validator(&expr[start..end]);
            for (start, end) in ranges.iter().skip(1) {
                if has_null_modifier(&expr[*start..*end]) {
                    detail = with_null(detail);
                }
            }
            return detail;
        }
        "v.partial" | "v.pick" | "v.omit" => {
            return call
                .and_then(|call| first_arg_range(expr, &call))
                .map(|(start, end)| classify_validator(&expr[start..end]))
                .unwrap_or_else(|| "unknown".to_string());
        }
        _ => {}
    }
    let mut detail = match path.as_str() {
        "z.string" | "z.coerce.string" | "z.uuid" | "z.email" | "z.url" | "z.uri"
        | "z.iso.datetime" | "z.iso.date" | "z.iso.time" | "z.date" | "z.literal" | "z.enum"
        | "z.nativeEnum" | "v.string" | "v.picklist" | "v.enum" | "v.date" | "v.isoDate"
        | "v.isoDateTime" | "v.isoTime" => "string".to_string(),
        "z.number" | "z.coerce.number" | "z.bigint" | "v.number" | "v.bigint" => {
            "number".to_string()
        }
        "z.boolean" | "z.coerce.boolean" | "v.boolean" => "boolean".to_string(),
        "z.array" | "v.array" => "unknown[]".to_string(),
        "z.object" | "z.strictObject" | "z.looseObject" | "z.record" | "v.object"
        | "v.strictObject" | "v.looseObject" | "v.record" => "object".to_string(),
        "z.any" | "z.unknown" | "v.any" | "v.unknown" => "unknown".to_string(),
        _ => {
            if path.starts_with("z.") || path.starts_with("v.") {
                "unknown".to_string()
            } else {
                path
            }
        }
    };
    if let Some(call) = call {
        let mut pos = call.after;
        loop {
            pos = skip_insignificant(expr, pos);
            if expr.as_bytes().get(pos) != Some(&b'.') {
                break;
            }
            let Some((member, after_member)) = read_identifier(expr, pos + 1) else {
                break;
            };
            pos = after_member;
            let member_call = read_call(expr, pos);
            match member.as_str() {
                "optional" | "nullable" | "nullish" => detail = with_null(detail),
                "array" => detail = "unknown[]".to_string(),
                "or" => {
                    if let Some(call) = &member_call {
                        if let Some((start, end)) = first_arg_range(expr, call) {
                            if expr[start..end].contains("null") {
                                detail = with_null(detail);
                            }
                        }
                    }
                }
                _ => {}
            }
            if let Some(call) = member_call {
                pos = call.after;
            }
        }
    }
    detail
}

fn first_arg_range(expr: &str, call: &CallArgs) -> Option<(usize, usize)> {
    split_ranges(expr, call.start, call.end).first().copied()
}

/// Keys of a Zod `pick`/`omit` object (`{ id: true }`) or a Valibot key list
/// (`["id", "name"]`).
fn keys_in_expr(text: &str, start: usize) -> Vec<String> {
    let pos = skip_insignificant(text, start);
    match text.as_bytes().get(pos) {
        Some(b'{') => {
            let Some(after) = find_matching(text, pos) else {
                return Vec::new();
            };
            split_ranges(text, pos + 1, after - 1)
                .into_iter()
                .filter_map(|(start, end)| {
                    let colon = find_top_level_colon(text, start, end)?;
                    Some(unquote_key(text[start..colon].trim()))
                })
                .collect()
        }
        Some(b'[') => {
            let Some(after) = find_matching(text, pos) else {
                return Vec::new();
            };
            split_ranges(text, pos + 1, after - 1)
                .into_iter()
                .map(|(start, end)| unquote_key(text[start..end].trim()))
                .filter(|key| !key.is_empty())
                .collect()
        }
        _ => Vec::new(),
    }
}

fn unquote_key(key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        let first = bytes[0];
        let last = bytes[trimmed.len() - 1];
        if (first == b'\'' && last == b'\'') || (first == b'"' && last == b'"') {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
    }
    trimmed.to_string()
}

fn is_identifier_path(expr: &str) -> bool {
    !expr.is_empty()
        && expr
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
}

fn read_callee_path(text: &str, pos: usize) -> Option<(String, usize)> {
    let (first, mut pos) = read_identifier(text, skip_insignificant(text, pos))?;
    let mut path = first;
    loop {
        let dot = skip_insignificant(text, pos);
        if text.as_bytes().get(dot) != Some(&b'.') {
            break;
        }
        let (segment, next) = read_identifier(text, dot + 1)?;
        path.push('.');
        path.push_str(&segment);
        pos = next;
    }
    Some((path, pos))
}

fn read_identifier(text: &str, pos: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let mut i = pos;
    if i >= bytes.len() || !(bytes[i].is_ascii_alphabetic() || matches!(bytes[i], b'_' | b'$')) {
        return None;
    }
    let start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$')) {
        i += 1;
    }
    Some((text[start..i].to_string(), i))
}

fn read_call(text: &str, pos: usize) -> Option<CallArgs> {
    let open = skip_insignificant(text, pos);
    if text.as_bytes().get(open) != Some(&b'(') {
        return None;
    }
    let after = find_matching(text, open)?;
    Some(CallArgs {
        start: open + 1,
        end: after - 1,
        after,
    })
}

/// Skip whitespace and `//` / `/* */` comments.
fn skip_insignificant(text: &str, mut pos: usize) -> usize {
    let bytes = text.as_bytes();
    loop {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'/' {
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        if pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'*' {
            pos += 2;
            while pos + 1 < bytes.len() && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
                pos += 1;
            }
            pos = (pos + 2).min(bytes.len());
            continue;
        }
        return pos;
    }
}

/// Find the end (just past the closing delimiter) of a balanced `()`, `[]`, or
/// `{}` group, skipping strings and comments.
fn find_matching(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let close = match bytes.get(open)? {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        _ => return None,
    };
    let mut depth = 0i32;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' | b'`' => i = skip_quoted(text, i),
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            byte if byte == bytes[open] => {
                depth += 1;
                i += 1;
            }
            byte if byte == close => {
                depth -= 1;
                if depth <= 0 {
                    return Some(i + 1);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn skip_quoted(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[pos];
    let mut i = pos + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

/// Split `[start, end)` at top-level commas, trimming whitespace and skipping
/// strings/comments. Nested brackets in validator/default expressions stay
/// inside one segment.
fn split_ranges(text: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut depth = 0i32;
    let mut segment = start;
    let mut i = start;
    while i < end {
        match bytes[i] {
            b'"' | b'\'' | b'`' => i = skip_quoted(text, i).min(end),
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < end && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(end);
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            b',' if depth == 0 => {
                push_trimmed_range(text, segment, i, &mut ranges);
                i += 1;
                segment = i;
            }
            _ => i += 1,
        }
    }
    push_trimmed_range(text, segment, end, &mut ranges);
    ranges
}

fn push_trimmed_range(text: &str, start: usize, end: usize, ranges: &mut Vec<(usize, usize)>) {
    let mut start = start;
    let mut end = end.min(text.len());
    while start < end && text.as_bytes()[start].is_ascii_whitespace() {
        start += 1;
    }
    while end > start && text.as_bytes()[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if start < end {
        ranges.push((start, end));
    }
}

fn find_top_level_colon(text: &str, start: usize, end: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut i = start;
    while i < end {
        match bytes[i] {
            b'"' | b'\'' | b'`' => i = skip_quoted(text, i).min(end),
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < end && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(end);
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            b':' if depth == 0 => return Some(i),
            _ => i += 1,
        }
    }
    None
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
