//! OpenAPI 3.x / Swagger 2.0 extractor.
//!
//! Handles JSON documents (`openapi.json`, `swagger.json`, or any `.json` whose
//! root advertises `openapi`/`swagger`) and the YAML subset used by OpenAPI
//! documents (`openapi.yaml`, `swagger.yml`, ...). No extra dependency is
//! pulled in: a small JSON parser and an indentation-based YAML parser feed the
//! same normalized tree.
//!
//! Extracted schema fields are normalized to the canonical IR spellings:
//!
//! | OpenAPI | IR detail |
//! | :--- | :--- |
//! | `type: string` + `format: uuid` / `date-time` | `string` |
//! | `type: string` + `format: int64` | `number` |
//! | `type: integer` / `number` | `number` |
//! | `type: boolean` | `boolean` |
//! | `type: array` | `array` |
//! | `type: object` / `properties` | `object` |
//! | `$ref: '#/components/schemas/User'` | `User` |
//!
//! Properties listed in a schema's `required` array are emitted as-is; optional
//! properties (and `nullable: true`) get a ` | null` suffix, matching the
//! `Option<T>` / `T | null` optionality convention used by the other
//! extractors. `allOf` members (including `$ref` members) are merged, so
//! composed schemas expose the full field set.

use crate::extract::util::IgnoreLines;
use crate::ir::{ContractNode, NodeKind};
use crate::lazy_re::LazyRe;
use std::collections::HashSet;

static RE_JSON_SPEC_KEY: LazyRe = LazyRe::new(r#""(?:openapi|swagger)"\s*:"#);

/// Files handled by this extractor.
pub fn handles(file: &str, text: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(lower.as_str());
    let ext = name.rsplit('.').next().unwrap_or("");
    if !matches!(ext, "json" | "yaml" | "yml") {
        return false;
    }
    if name.starts_with("openapi") || name.starts_with("swagger") {
        return true;
    }
    match ext {
        "json" => RE_JSON_SPEC_KEY.is_match(text),
        _ => text.lines().any(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with("openapi:") || trimmed.starts_with("swagger:")
        }),
    }
}

/// Normalized document node shared by the JSON and YAML parsers.
#[derive(Debug)]
struct Value {
    kind: ValueKind,
    line: u32,
}

#[derive(Debug)]
enum ValueKind {
    Scalar(String),
    Bool(bool),
    Null,
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        match &self.kind {
            ValueKind::Map(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match &self.kind {
            ValueKind::Scalar(s) => Some(s),
            _ => None,
        }
    }

    fn as_list(&self) -> Option<&[Value]> {
        match &self.kind {
            ValueKind::List(items) => Some(items),
            _ => None,
        }
    }

    fn as_map(&self) -> Option<&[(String, Value)]> {
        match &self.kind {
            ValueKind::Map(entries) => Some(entries),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match &self.kind {
            ValueKind::Bool(b) => Some(*b),
            ValueKind::Scalar(s) => match s.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }
}

/// Extract schemas from `components.schemas` (OpenAPI 3.x) or `definitions`
/// (Swagger 2.0) into `out`.
pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let ignores = IgnoreLines::parse(text);
    let lower = file.to_ascii_lowercase();
    let root = if lower.ends_with(".json") {
        parse_json(text)
    } else {
        parse_yaml(text)
    };
    let Some(root) = root else { return };
    let Some(schemas) = root
        .get("components")
        .and_then(|components| components.get("schemas"))
        .or_else(|| root.get("definitions"))
    else {
        return;
    };
    let Some(entries) = schemas.as_map() else {
        return;
    };
    for (name, schema) in entries {
        extract_schema(file, name, schema, entries, &ignores, out);
    }
}

fn extract_schema(
    file: &str,
    name: &str,
    schema: &Value,
    schemas: &[(String, Value)],
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
) {
    if ignores.is_ignored(schema.line) {
        return;
    }
    let (properties, required) = collect_object(schema, schemas);
    let detail = if properties.is_empty() {
        ir_type(schema)
    } else {
        "object".to_string()
    };
    out.push(ContractNode::new(
        NodeKind::JsonField,
        "openapi",
        file,
        schema.line,
        name.to_string(),
        "schema".to_string(),
        detail,
    ));
    for (property, property_schema) in properties {
        if ignores.is_ignored(property_schema.line) {
            continue;
        }
        let mut detail = ir_type(property_schema);
        if !required.contains(&property) || is_nullable(property_schema) {
            detail.push_str(" | null");
        }
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "openapi",
            file,
            property_schema.line,
            format!("{name}.{property}"),
            name.to_string(),
            detail,
        ));
    }
}

/// Merge a schema's own `properties`/`required` with every inline `allOf`
/// member (and `$ref` members resolved against the document's schema map).
fn collect_object<'a>(
    schema: &'a Value,
    schemas: &'a [(String, Value)],
) -> (Vec<(&'a str, &'a Value)>, Vec<&'a str>) {
    let mut properties: Vec<(&'a str, &'a Value)> = Vec::new();
    let mut required: Vec<&'a str> = Vec::new();
    let mut seen_refs = HashSet::new();
    collect_into(
        schema,
        schemas,
        &mut properties,
        &mut required,
        0,
        &mut seen_refs,
    );
    let mut seen_names = HashSet::new();
    properties.retain(|(name, _)| seen_names.insert(*name));
    required.sort_unstable();
    required.dedup();
    (properties, required)
}

fn collect_into<'a>(
    schema: &'a Value,
    schemas: &'a [(String, Value)],
    properties: &mut Vec<(&'a str, &'a Value)>,
    required: &mut Vec<&'a str>,
    depth: usize,
    seen_refs: &mut HashSet<String>,
) {
    if depth > 8 {
        return;
    }
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let target = ref_name(reference);
        if !seen_refs.insert(target.clone()) {
            return;
        }
        if let Some((_, resolved)) = schemas.iter().find(|(name, _)| *name == target) {
            collect_into(
                resolved,
                schemas,
                properties,
                required,
                depth + 1,
                seen_refs,
            );
        }
        return;
    }
    if let Some(map) = schema.get("properties").and_then(Value::as_map) {
        for (name, value) in map {
            properties.push((name.as_str(), value));
        }
    }
    if let Some(list) = schema.get("required").and_then(Value::as_list) {
        for value in list {
            if let Some(name) = value.as_str() {
                required.push(name);
            }
        }
    }
    if let Some(all_of) = schema.get("allOf").and_then(Value::as_list) {
        for member in all_of {
            collect_into(member, schemas, properties, required, depth + 1, seen_refs);
        }
    }
}

/// Canonical IR type for a schema fragment.
fn ir_type(schema: &Value) -> String {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        return ref_name(reference);
    }
    if let Some(ty) = schema_type(schema) {
        return match ty.as_str() {
            "string" => match schema.get("format").and_then(Value::as_str) {
                // `format` can refine the wire primitive; int64 on a string is
                // unusual but maps to the same number contract as JSON numbers.
                Some("int64" | "int32" | "int" | "float" | "double") => "number".to_string(),
                _ => "string".to_string(),
            },
            "integer" | "number" => "number".to_string(),
            "boolean" => "boolean".to_string(),
            "array" => "unknown[]".to_string(),
            "object" => "object".to_string(),
            "null" => "null".to_string(),
            _ => "unknown".to_string(),
        };
    }
    if schema.get("properties").is_some() {
        return "object".to_string();
    }
    if schema.get("items").is_some() {
        return "unknown[]".to_string();
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_list) {
        return infer_enum_type(values);
    }
    // Composition without an explicit `type`: `allOf: [{$ref: X}]` is the
    // standard way to attach a description or `nullable` to a reference, and
    // `oneOf`/`anyOf` of one non-null member behaves the same way.
    for key in ["allOf", "oneOf", "anyOf"] {
        if let Some(members) = schema.get(key).and_then(Value::as_list) {
            let mut resolved: Option<String> = None;
            for member in members {
                let ty = ir_type(member);
                if ty == "null" || ty.is_empty() {
                    continue;
                }
                match &resolved {
                    None => resolved = Some(ty),
                    Some(existing) if *existing == ty => {}
                    Some(_) => return "unknown".to_string(),
                }
            }
            if let Some(ty) = resolved {
                return ty;
            }
        }
    }
    "unknown".to_string()
}

/// OpenAPI 3.0 uses `type: string`; 3.1 allows `type: ["string", "null"]`.
fn schema_type(schema: &Value) -> Option<String> {
    if let Some(ty) = schema.get("type").and_then(Value::as_str) {
        return Some(ty.to_string());
    }
    let list = schema.get("type").and_then(Value::as_list)?;
    list.iter()
        .filter_map(Value::as_str)
        .find(|ty| *ty != "null")
        .map(str::to_string)
}

fn is_nullable(schema: &Value) -> bool {
    if schema
        .get("nullable")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return true;
    }
    schema
        .get("type")
        .and_then(Value::as_list)
        .is_some_and(|list| list.iter().any(|value| value.as_str() == Some("null")))
}

fn infer_enum_type(values: &[Value]) -> String {
    for value in values {
        match &value.kind {
            ValueKind::Scalar(s) => {
                if s.parse::<f64>().is_ok() {
                    return "number".to_string();
                }
                if s == "true" || s == "false" {
                    return "boolean".to_string();
                }
                return "string".to_string();
            }
            ValueKind::Bool(_) => return "boolean".to_string(),
            ValueKind::Null => continue,
            _ => return "object".to_string(),
        }
    }
    "string".to_string()
}

fn ref_name(reference: &str) -> String {
    reference
        .rsplit('/')
        .next()
        .unwrap_or(reference)
        .trim()
        .to_string()
}

// ---------------------------------------------------------------------------
// Minimal JSON parser
// ---------------------------------------------------------------------------

struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn new(text: &str) -> Self {
        let mut starts = vec![0];
        for (i, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(i + 1);
            }
        }
        Self { starts }
    }

    fn line(&self, pos: usize) -> u32 {
        self.starts.partition_point(|start| *start <= pos).max(1) as u32
    }
}

struct JsonParser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    lines: LineIndex,
    depth: usize,
}

fn parse_json(text: &str) -> Option<Value> {
    let mut parser = JsonParser {
        text,
        bytes: text.as_bytes(),
        pos: 0,
        lines: LineIndex::new(text),
        depth: 0,
    };
    parser.skip_ws();
    parser.value()
}

impl JsonParser<'_> {
    fn skip_ws(&mut self) {
        while matches!(self.bytes.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self) -> Option<Value> {
        self.skip_ws();
        let pos = self.pos;
        let line = self.lines.line(pos);
        let kind = match self.peek()? {
            b'{' => {
                self.pos += 1;
                self.depth += 1;
                if self.depth > 128 {
                    return None;
                }
                let mut entries = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    self.depth -= 1;
                    return Some(Value {
                        kind: ValueKind::Map(entries),
                        line,
                    });
                }
                loop {
                    self.skip_ws();
                    let key = self.string()?;
                    self.skip_ws();
                    self.expect(b':')?;
                    let value = self.value()?;
                    entries.push((key, value));
                    self.skip_ws();
                    match self.peek()? {
                        b',' => self.pos += 1,
                        b'}' => {
                            self.pos += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
                self.depth -= 1;
                ValueKind::Map(entries)
            }
            b'[' => {
                self.pos += 1;
                self.depth += 1;
                if self.depth > 128 {
                    return None;
                }
                let mut items = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    self.depth -= 1;
                    return Some(Value {
                        kind: ValueKind::List(items),
                        line,
                    });
                }
                loop {
                    items.push(self.value()?);
                    self.skip_ws();
                    match self.peek()? {
                        b',' => self.pos += 1,
                        b']' => {
                            self.pos += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
                self.depth -= 1;
                ValueKind::List(items)
            }
            b'"' => ValueKind::Scalar(self.string()?),
            b't' => {
                self.expect_word("true")?;
                ValueKind::Bool(true)
            }
            b'f' => {
                self.expect_word("false")?;
                ValueKind::Bool(false)
            }
            b'n' => {
                self.expect_word("null")?;
                ValueKind::Null
            }
            b'-' | b'0'..=b'9' => ValueKind::Scalar(self.number()?),
            _ => return None,
        };
        Some(Value { kind, line })
    }

    fn string(&mut self) -> Option<String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while let Some(byte) = self.peek() {
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.pos += 1;
                    match self.peek()? {
                        b'"' => {
                            out.push('"');
                            self.pos += 1;
                        }
                        b'\\' => {
                            out.push('\\');
                            self.pos += 1;
                        }
                        b'/' => {
                            out.push('/');
                            self.pos += 1;
                        }
                        b'b' => {
                            out.push('\u{8}');
                            self.pos += 1;
                        }
                        b'f' => {
                            out.push('\u{c}');
                            self.pos += 1;
                        }
                        b'n' => {
                            out.push('\n');
                            self.pos += 1;
                        }
                        b'r' => {
                            out.push('\r');
                            self.pos += 1;
                        }
                        b't' => {
                            out.push('\t');
                            self.pos += 1;
                        }
                        b'u' => {
                            self.pos += 1;
                            let high = self.hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&high) {
                                self.expect(b'\\')?;
                                self.expect(b'u')?;
                                let low = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return None;
                                }
                                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
                            } else {
                                high
                            };
                            out.push(char::from_u32(code)?);
                        }
                        _ => return None,
                    }
                }
                _ => {
                    let ch = self.text.get(self.pos..)?.chars().next()?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        None
    }

    fn hex4(&mut self) -> Option<u32> {
        let hex = self.text.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        u32::from_str_radix(hex, 16).ok()
    }

    fn number(&mut self) -> Option<String> {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            None
        } else {
            Some(self.text[start..self.pos].to_string())
        }
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Some(())
        } else {
            None
        }
    }

    fn expect_word(&mut self, word: &str) -> Option<()> {
        if self.text.get(self.pos..)?.starts_with(word) {
            self.pos += word.len();
            Some(())
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Minimal YAML parser (maps, lists, flow collections, block scalars)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct YLine {
    indent: usize,
    content: String,
    line: u32,
}

const MAX_YAML_DEPTH: usize = 64;

fn parse_yaml(text: &str) -> Option<Value> {
    let lines = yaml_lines(text);
    let first = lines.first()?;
    parse_block(&lines, 0, first.indent, 0).map(|(value, _)| value)
}

fn yaml_lines(text: &str) -> Vec<YLine> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line_no = i as u32 + 1;
        let without_comment = strip_yaml_comment(raw.trim_end());
        let content = without_comment.trim();
        if content.is_empty() || content == "---" || content == "..." {
            continue;
        }
        let indent = without_comment.chars().take_while(|c| *c == ' ').count();
        out.push(YLine {
            indent,
            content: content.to_string(),
            line: line_no,
        });
    }
    fold_yaml_continuations(out)
}

/// True when `s` leaves a flow collection (`[` / `{`) open outside quoted
/// scalars, so the value continues on the following lines.
fn flow_is_open(s: &str) -> bool {
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    for c in s.chars() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '[' | '{' if !in_single && !in_double => depth += 1,
            ']' | '}' if !in_single && !in_double => depth -= 1,
            _ => {}
        }
    }
    depth > 0
}

/// The inline scalar value of a line, or `None` when the line opens a nested
/// block (no value after `:`), starts a block scalar (`|` / `>`), or is a list
/// item that begins an inline map (`- key: value`).
fn inline_scalar_value(content: &str) -> Option<&str> {
    if is_list_item(content) {
        let after = content.trim_start_matches('-').trim();
        if after.is_empty() || split_key(after).is_some() {
            return None;
        }
        return Some(after);
    }
    let (_, rest) = split_key(content)?;
    let rest = rest.trim();
    if rest.is_empty() || rest.starts_with('|') || rest.starts_with('>') {
        return None;
    }
    Some(rest)
}

/// Fold YAML continuation lines into the line they belong to.
///
/// A plain scalar may wrap onto more-indented lines, and a flow collection may
/// span lines:
///
/// ```yaml
/// description: this is a
///   multi-line description
/// required: [id,
///   email]
/// ```
///
/// Without folding, the continuation line is parsed as its own entry, `split_key`
/// fails on it, and the whole document collapses to zero nodes.
fn fold_yaml_continuations(lines: Vec<YLine>) -> Vec<YLine> {
    let mut out: Vec<YLine> = Vec::new();
    for line in lines {
        if let Some(prev) = out.last_mut() {
            if line.indent > prev.indent
                && (flow_is_open(&prev.content) || inline_scalar_value(&prev.content).is_some())
            {
                prev.content.push(' ');
                prev.content.push_str(&line.content);
                continue;
            }
        }
        out.push(line);
    }
    out
}

fn parse_block(lines: &[YLine], i: usize, indent: usize, depth: usize) -> Option<(Value, usize)> {
    if depth > MAX_YAML_DEPTH {
        return None;
    }
    let line = lines.get(i)?;
    let indent = line.indent.max(indent);
    if is_list_item(&line.content) {
        parse_list(lines, i, indent, depth)
    } else {
        parse_map(lines, i, indent, depth)
    }
}

fn is_list_item(content: &str) -> bool {
    content == "-" || content.starts_with("- ")
}

fn parse_map(lines: &[YLine], mut i: usize, indent: usize, depth: usize) -> Option<(Value, usize)> {
    let first_line = lines.get(i)?.line;
    let mut entries = Vec::new();
    while i < lines.len() && lines[i].indent == indent && !is_list_item(&lines[i].content) {
        let (key, rest) = split_key(&lines[i].content)?;
        let key = unquote(key.trim());
        let value_text = rest.trim();
        let line = lines[i].line;
        if value_text.is_empty() {
            let nested = lines.get(i + 1).map(|next| next.indent);
            if let Some(next_indent) = nested {
                if next_indent > indent {
                    let (mut child, next) = parse_block(lines, i + 1, next_indent, depth + 1)?;
                    // Anchor the child to its key line: `seam-ignore` on the key
                    // line (e.g. `passwordHash: # seam-ignore`) must suppress it.
                    child.line = line;
                    entries.push((key, child));
                    i = next;
                    continue;
                }
            }
            entries.push((
                key,
                Value {
                    kind: ValueKind::Null,
                    line,
                },
            ));
            i += 1;
        } else if value_text.starts_with('|') || value_text.starts_with('>') {
            let mut block = String::new();
            let mut k = i + 1;
            while k < lines.len() && lines[k].indent > indent {
                if !block.is_empty() {
                    block.push('\n');
                }
                block.push_str(&lines[k].content);
                k += 1;
            }
            entries.push((
                key,
                Value {
                    kind: ValueKind::Scalar(block),
                    line,
                },
            ));
            i = k;
        } else {
            entries.push((key, parse_scalar_or_flow(value_text, line)));
            i += 1;
        }
    }
    Some((
        Value {
            kind: ValueKind::Map(entries),
            line: first_line,
        },
        i,
    ))
}

fn parse_list(
    lines: &[YLine],
    mut i: usize,
    indent: usize,
    depth: usize,
) -> Option<(Value, usize)> {
    let first_line = lines.get(i)?.line;
    let mut items = Vec::new();
    while i < lines.len() && lines[i].indent == indent && is_list_item(&lines[i].content) {
        let dash_at = lines[i].content.find('-').unwrap_or(0);
        let after_dash = &lines[i].content[dash_at + 1..];
        let padding = after_dash.chars().take_while(|c| *c == ' ').count();
        let rest = after_dash.trim().to_string();
        let line = lines[i].line;
        if rest.is_empty() {
            let nested = lines.get(i + 1).map(|next| next.indent);
            if let Some(next_indent) = nested {
                if next_indent > indent {
                    let (child, next) = parse_block(lines, i + 1, next_indent, depth + 1)?;
                    items.push(child);
                    i = next;
                    continue;
                }
            }
            items.push(Value {
                kind: ValueKind::Null,
                line,
            });
            i += 1;
        } else if split_key(&rest).is_some() {
            // `- key: value` starts an inline map item; subsequent more-indented
            // lines belong to the same item. Keep the content column so extra
            // padding after the dash (`-   key: value`) still aligns.
            let item_indent = indent + dash_at + 1 + padding;
            let mut synthetic = vec![YLine {
                indent: item_indent,
                content: rest,
                line,
            }];
            let mut k = i + 1;
            while k < lines.len() && lines[k].indent > indent {
                synthetic.push(lines[k].clone());
                k += 1;
            }
            let (child, _) = parse_block(&synthetic, 0, item_indent, depth + 1)?;
            items.push(child);
            i = k;
        } else {
            items.push(parse_scalar_or_flow(&rest, line));
            i += 1;
        }
    }
    Some((
        Value {
            kind: ValueKind::List(items),
            line: first_line,
        },
        i,
    ))
}

fn parse_scalar_or_flow(text: &str, line: u32) -> Value {
    let trimmed = text.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let items = split_flow(inner)
            .into_iter()
            .map(|item| parse_scalar_or_flow(item, line))
            .collect();
        return Value {
            kind: ValueKind::List(items),
            line,
        };
    }
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut entries = Vec::new();
        for part in split_flow(inner) {
            if let Some((key, value)) = split_key(part.trim()) {
                entries.push((
                    unquote(key.trim()),
                    parse_scalar_or_flow(value.trim(), line),
                ));
            }
        }
        return Value {
            kind: ValueKind::Map(entries),
            line,
        };
    }
    let value = unquote(trimmed);
    let kind = match value.as_str() {
        "true" => ValueKind::Bool(true),
        "false" => ValueKind::Bool(false),
        "null" | "~" => ValueKind::Null,
        _ => ValueKind::Scalar(value),
    };
    Value { kind, line }
}

fn split_key(s: &str) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '[' | '{' if !in_single && !in_double => depth += 1,
            ']' | '}' if !in_single && !in_double => depth -= 1,
            ':' if !in_single && !in_double && depth == 0 => {
                let rest = &s[i + 1..];
                if rest.is_empty() || rest.starts_with(' ') {
                    return Some((&s[..i], rest));
                }
            }
            _ => {}
        }
    }
    None
}

fn split_flow(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    for (i, c) in s.char_indices() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '[' | '{' if !in_single && !in_double => depth += 1,
            ']' | '}' if !in_single && !in_double => depth -= 1,
            ',' if !in_single && !in_double && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let last = s[start..].trim();
    if !last.is_empty() {
        out.push(last);
    }
    out
}

fn strip_yaml_comment(s: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_ws = true;
    for (i, c) in s.char_indices() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single && !in_double && prev_ws => return &s[..i],
            _ => {}
        }
        prev_ws = c.is_whitespace();
    }
    s
}

fn unquote(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        let first = bytes[0];
        let last = bytes[trimmed.len() - 1];
        if (first == b'\'' && last == b'\'') || (first == b'"' && last == b'"') {
            return trimmed[1..trimmed.len() - 1]
                .replace("\\\"", "\"")
                .replace("\\'", "'")
                .replace("\\\\", "\\");
        }
    }
    trimmed.to_string()
}
