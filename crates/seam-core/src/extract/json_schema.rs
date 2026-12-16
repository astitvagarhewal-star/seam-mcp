//! JSON Schema (Draft-07, 2019-09, 2020-12) and Apache Avro `.avsc` extractor.
//!
//! Both formats are JSON documents, so one small recursive-descent JSON parser
//! (with line tracking and `//` / `/* */` comment skipping for `seam-ignore`
//! directives) feeds two emitters:
//!
//! ## JSON Schema
//!
//! - `$defs` (2019-09 / 2020-12) and `definitions` (Draft-07) become schema
//!   nodes; a root schema with its own contract (`properties`, `type`, `enum`,
//!   `$ref`, `allOf`, ...) is named from `title`, `$id`, or the file name.
//! - Properties in `required` are non-optional; every other property and every
//!   `type: ["string", "null"]`, `nullable: true`, or nullable `enum`/union
//!   gets the ` | null` suffix used across the other extractors.
//! - `$ref` properties preserve the referenced schema name (`#/$defs/Address`
//!   → `Address`), and `allOf` members (including `$ref` members) merge their
//!   properties and `required` lists.
//! - `format` refines primitives (`uuid` / `date-time` / `email` → `string`,
//!   `int64` / `float` / `double` → `number`).
//!
//! ## Avro `.avsc`
//!
//! - Named `record` declarations become schema nodes (`Record.field`);
//!   nested records (including records inside unions, arrays, and maps) are
//!   extracted too and referenced by their short name.
//! - Unions containing `"null"` make the field nullable (`T | null`).
//! - Logical types normalize to canonical IR: `timestamp-millis` /
//!   `timestamp-micros` / `date` / `time-millis` / `uuid` / `duration` →
//!   `string`; `decimal` → `number`.

use crate::extract::util::IgnoreLines;
use crate::ir::{ContractNode, NodeKind};
use std::collections::{HashMap, HashSet};

/// Files handled by this extractor.
pub fn handles(file: &str, text: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(".avsc") || lower.ends_with(".avro") {
        return true;
    }
    if !lower.ends_with(".json") {
        return false;
    }
    let name = lower.rsplit('/').next().unwrap_or(lower.as_str());
    if name.ends_with(".schema.json")
        || name.ends_with(".jsonschema.json")
        || name.contains("json-schema")
        || name.contains("jsonschema")
    {
        return true;
    }
    if text.contains("\"$schema\"")
        && (text.contains("json-schema")
            || text.contains("json-schema.org")
            || text.contains("draft"))
    {
        return true;
    }
    lower.contains("schema")
        && (text.contains("\"properties\"")
            || text.contains("\"$defs\"")
            || text.contains("\"definitions\"")
            || text.contains("\"enum\""))
}

/// Extract JSON Schema or Avro contract nodes from `text` into `out`.
pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(".avsc") || lower.ends_with(".avro") {
        extract_avro(file, text, out);
    } else {
        extract_json_schema(file, text, out);
    }
}

// ---------------------------------------------------------------------------
// Normalized JSON value tree (with line numbers and key lines)
// ---------------------------------------------------------------------------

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
    Map(Vec<Entry>),
}

#[derive(Debug)]
struct Entry {
    key: String,
    key_line: u32,
    value: Value,
}

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        self.get_entry(key).map(|entry| &entry.value)
    }

    fn get_entry(&self, key: &str) -> Option<&Entry> {
        match &self.kind {
            ValueKind::Map(entries) => entries.iter().find(|entry| entry.key == key),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match &self.kind {
            ValueKind::Scalar(s) => Some(s),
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

    fn as_list(&self) -> Option<&[Value]> {
        match &self.kind {
            ValueKind::List(items) => Some(items),
            _ => None,
        }
    }

    fn as_map(&self) -> Option<&[Entry]> {
        match &self.kind {
            ValueKind::Map(entries) => Some(entries),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Minimal JSON parser with line numbers and comment skipping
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
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut parser = JsonParser {
        text,
        bytes: text.as_bytes(),
        pos: 0,
        lines: LineIndex::new(text),
        depth: 0,
    };
    parser.skip_ws();
    let value = parser.value()?;
    parser.skip_ws();
    if parser.pos == parser.bytes.len() {
        Some(value)
    } else {
        None
    }
}

impl JsonParser<'_> {
    fn skip_ws(&mut self) {
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.pos += 1;
            }
            match (self.peek(), self.peek_at(1)) {
                (Some(b'/'), Some(b'/')) => {
                    self.pos += 2;
                    while let Some(byte) = self.peek() {
                        if byte == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                (Some(b'/'), Some(b'*')) => {
                    self.pos += 2;
                    while self.pos < self.bytes.len() {
                        if self.bytes[self.pos] == b'*'
                            && self.bytes.get(self.pos + 1) == Some(&b'/')
                        {
                            self.pos += 2;
                            break;
                        }
                        self.pos += 1;
                    }
                }
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos.checked_add(offset)?).copied()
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
                    let key_line = self.lines.line(self.pos);
                    let key = self.string()?;
                    self.skip_ws();
                    self.expect(b':')?;
                    let value = self.value()?;
                    entries.push(Entry {
                        key,
                        key_line,
                        value,
                    });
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
        let end = self.pos.checked_add(4)?;
        let hex = self.text.get(self.pos..end)?;
        self.pos = end;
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
            self.text.get(start..self.pos).map(str::to_string)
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
// JSON Schema extraction
// ---------------------------------------------------------------------------

struct Prop<'a> {
    name: &'a str,
    key_line: u32,
    schema: &'a Value,
}

fn extract_json_schema(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let ignores = IgnoreLines::parse(text);
    let Some(root) = parse_json(text) else {
        return;
    };
    if root.as_map().is_none() {
        return;
    }

    let mut defs: Vec<(String, &Value, u32)> = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    for keyword in ["$defs", "definitions"] {
        let Some(entries) = root.get(keyword).and_then(Value::as_map) else {
            continue;
        };
        for entry in entries {
            if entry.key.is_empty() {
                continue;
            }
            if seen_names.insert(entry.key.clone()) {
                defs.push((entry.key.clone(), &entry.value, entry.key_line));
            }
        }
    }

    let def_map: HashMap<&str, &Value> = defs
        .iter()
        .map(|(name, value, _)| (name.as_str(), *value))
        .collect();

    for (name, schema, key_line) in &defs {
        if ignores.is_ignored(*key_line) || ignores.is_ignored(schema.line) {
            continue;
        }
        emit_json_schema(file, name, schema, &def_map, &ignores, out);
    }

    if schema_is_meaningful(&root) && !ignores.is_ignored(root.line) {
        let name = root_schema_name(file, &root);
        if !name.is_empty() && !seen_names.contains(&name) {
            emit_json_schema(file, &name, &root, &def_map, &ignores, out);
        }
    }
}

fn schema_is_meaningful(schema: &Value) -> bool {
    [
        "properties",
        "type",
        "enum",
        "allOf",
        "oneOf",
        "anyOf",
        "items",
        "$ref",
        "format",
        "const",
    ]
    .iter()
    .any(|key| schema.get(key).is_some())
}

fn root_schema_name(file: &str, root: &Value) -> String {
    if let Some(title) = root.get("title").and_then(Value::as_str) {
        let title = title.trim();
        if !title.is_empty() {
            return title.to_string();
        }
    }
    for key in ["$id", "id"] {
        if let Some(id) = root.get(key).and_then(Value::as_str) {
            let last = id.trim_end_matches('/').rsplit('/').next().unwrap_or(id);
            let last = last.split(['?', '#']).next().unwrap_or(last);
            let stem = strip_schema_suffix(last);
            if !stem.is_empty() {
                return stem.to_string();
            }
        }
    }
    let path = file.replace('\\', "/");
    let base = path.rsplit('/').next().unwrap_or(path.as_str());
    strip_schema_suffix(base).trim().to_string()
}

fn strip_schema_suffix(name: &str) -> &str {
    for suffix in [
        ".jsonschema.json",
        ".schema.json",
        ".jsonschema",
        ".json",
        ".avsc",
        ".avro",
    ] {
        if name.len() < suffix.len() {
            continue;
        }
        let cut = name.len() - suffix.len();
        if !name.is_char_boundary(cut) {
            continue;
        }
        if name[cut..].eq_ignore_ascii_case(suffix) {
            return &name[..cut];
        }
    }
    name
}

fn emit_json_schema(
    file: &str,
    name: &str,
    schema: &Value,
    defs: &HashMap<&str, &Value>,
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
) {
    if name.is_empty() {
        return;
    }
    let (properties, required) = collect_properties(schema, defs, 0, &mut HashSet::new());
    let marker_detail = if properties.is_empty() {
        json_schema_type(schema, 0).0
    } else {
        "object".to_string()
    };
    out.push(ContractNode::new(
        NodeKind::JsonField,
        "json_schema",
        file,
        schema.line,
        name.to_string(),
        "schema".to_string(),
        marker_detail,
    ));
    for prop in properties {
        if ignores.is_ignored(prop.key_line) || ignores.is_ignored(prop.schema.line) {
            continue;
        }
        let (mut detail, type_nullable) = json_schema_type(prop.schema, 0);
        let nullable = type_nullable || !required.contains(&prop.name);
        if nullable && detail != "null" && !detail.ends_with(" | null") && !detail.is_empty() {
            detail.push_str(" | null");
        }
        if detail.is_empty() {
            detail = "unknown".to_string();
        }
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "json_schema",
            file,
            prop.schema.line,
            format!("{name}.{}", prop.name),
            name.to_string(),
            detail,
        ));
    }
}

fn collect_properties<'a>(
    schema: &'a Value,
    defs: &HashMap<&str, &'a Value>,
    depth: usize,
    seen_refs: &mut HashSet<String>,
) -> (Vec<Prop<'a>>, Vec<&'a str>) {
    let mut properties = Vec::new();
    let mut required = Vec::new();
    collect_properties_into(
        schema,
        defs,
        depth,
        seen_refs,
        &mut properties,
        &mut required,
    );
    let mut seen_names = HashSet::new();
    properties.retain(|prop| seen_names.insert(prop.name));
    required.sort_unstable();
    required.dedup();
    (properties, required)
}

fn collect_properties_into<'a>(
    schema: &'a Value,
    defs: &HashMap<&str, &'a Value>,
    depth: usize,
    seen_refs: &mut HashSet<String>,
    properties: &mut Vec<Prop<'a>>,
    required: &mut Vec<&'a str>,
) {
    if depth > 16 {
        return;
    }
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let target = ref_name(reference);
        if seen_refs.insert(target.clone()) {
            if let Some(resolved) = defs.get(target.as_str()) {
                collect_properties_into(resolved, defs, depth + 1, seen_refs, properties, required);
            }
        }
    }
    if let Some(entries) = schema.get("properties").and_then(Value::as_map) {
        for entry in entries {
            properties.push(Prop {
                name: entry.key.as_str(),
                key_line: entry.key_line,
                schema: &entry.value,
            });
        }
    }
    if let Some(list) = schema.get("required").and_then(Value::as_list) {
        for value in list {
            if let Some(name) = value.as_str() {
                required.push(name);
            }
        }
    }
    if let Some(members) = schema.get("allOf").and_then(Value::as_list) {
        for member in members {
            collect_properties_into(member, defs, depth + 1, seen_refs, properties, required);
        }
    }
}

fn json_schema_type(schema: &Value, depth: usize) -> (String, bool) {
    if depth > 16 {
        return ("unknown".to_string(), false);
    }
    let mut nullable = schema
        .get("nullable")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        return (ref_name(reference), nullable);
    }
    let enum_values = schema.get("enum").and_then(Value::as_list);
    if let Some(values) = enum_values {
        if values.iter().any(is_json_null) {
            nullable = true;
        }
    }
    if let Some(type_value) = schema.get("type") {
        if let Some(ty) = type_value.as_str() {
            if ty == "null" {
                return ("null".to_string(), true);
            }
            let (base, extra_null) = map_json_type(ty, schema);
            return (base, nullable || extra_null);
        }
        if let Some(list) = type_value.as_list() {
            let mut first: Option<&str> = None;
            for item in list {
                if is_json_null(item) {
                    nullable = true;
                } else if let Some(ty) = item.as_str() {
                    if ty == "null" {
                        nullable = true;
                    } else if first.is_none() {
                        first = Some(ty);
                    }
                }
            }
            if let Some(ty) = first {
                let (base, extra_null) = map_json_type(ty, schema);
                return (base, nullable || extra_null);
            }
            return ("null".to_string(), true);
        }
    }
    if schema.get("properties").is_some() {
        return ("object".to_string(), nullable);
    }
    if schema.get("items").is_some() {
        return ("unknown[]".to_string(), nullable);
    }
    if let Some(values) = enum_values {
        return (infer_enum_type(values), nullable);
    }
    if let Some(format) = schema.get("format").and_then(Value::as_str) {
        if let Some(base) = format_type(format) {
            return (base.to_string(), nullable);
        }
    }
    if let Some(members) = schema.get("allOf").and_then(Value::as_list) {
        for member in members {
            let (base, extra) = json_schema_type(member, depth + 1);
            if base != "unknown" && !base.is_empty() {
                return (base, nullable || extra);
            }
        }
    }
    for combinator in ["oneOf", "anyOf"] {
        let Some(members) = schema.get(combinator).and_then(Value::as_list) else {
            continue;
        };
        if members.iter().any(is_null_schema) {
            nullable = true;
        }
        let non_null: Vec<&Value> = members.iter().filter(|v| !is_null_schema(v)).collect();
        if non_null.is_empty() {
            return ("null".to_string(), true);
        }
        if let Some(first) = non_null.first() {
            let (base, extra) = json_schema_type(first, depth + 1);
            let all_same = non_null
                .iter()
                .skip(1)
                .all(|member| json_schema_type(member, depth + 1).0 == base);
            if all_same {
                return (base, nullable || extra);
            }
        }
        return ("unknown".to_string(), nullable);
    }
    ("unknown".to_string(), nullable)
}

fn map_json_type(ty: &str, schema: &Value) -> (String, bool) {
    match ty.trim() {
        "string" => {
            let format = schema.get("format").and_then(Value::as_str);
            match format {
                Some(f)
                    if matches!(
                        f.trim().to_ascii_lowercase().as_str(),
                        "int32" | "int64" | "int" | "float" | "double"
                    ) =>
                {
                    ("number".to_string(), false)
                }
                _ => ("string".to_string(), false),
            }
        }
        "integer" | "number" => ("number".to_string(), false),
        "boolean" => ("boolean".to_string(), false),
        "array" => ("unknown[]".to_string(), false),
        "object" => ("object".to_string(), false),
        "null" => ("null".to_string(), true),
        _ => ("unknown".to_string(), false),
    }
}

fn format_type(format: &str) -> Option<&'static str> {
    match format.trim().to_ascii_lowercase().as_str() {
        "int32" | "int64" | "int" | "float" | "double" | "decimal" => Some("number"),
        "uuid" | "date-time" | "date" | "time" | "email" | "uri" | "url" | "hostname" | "ipv4"
        | "ipv6" | "duration" | "binary" | "byte" => Some("string"),
        _ => None,
    }
}

fn is_json_null(value: &Value) -> bool {
    matches!(value.kind, ValueKind::Null)
}

/// A combinator branch is a null schema when it is literal `null` or
/// `{"type": "null"}`.
fn is_null_schema(value: &Value) -> bool {
    is_json_null(value) || value.get("type").and_then(Value::as_str) == Some("null")
}

fn infer_enum_type(values: &[Value]) -> String {
    for value in values {
        match &value.kind {
            ValueKind::Scalar(s) => {
                if s.parse::<f64>().is_ok() {
                    return "number".to_string();
                }
                return "string".to_string();
            }
            ValueKind::Bool(_) => return "boolean".to_string(),
            ValueKind::List(_) => return "unknown[]".to_string(),
            ValueKind::Map(_) => return "object".to_string(),
            ValueKind::Null => {}
        }
    }
    "null".to_string()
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
// Avro `.avsc` extraction
// ---------------------------------------------------------------------------

fn extract_avro(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let ignores = IgnoreLines::parse(text);
    let Some(root) = parse_json(text) else {
        return;
    };
    extract_avro_root(file, &root, &ignores, out, 0);
}

fn extract_avro_root(
    file: &str,
    value: &Value,
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
    depth: usize,
) {
    if depth > 32 {
        return;
    }
    match &value.kind {
        ValueKind::Map(_) => {
            if is_avro_record(value) {
                let name = avro_record_name(value, file, true);
                emit_avro_record(file, &name, value, ignores, out, depth);
                return;
            }
            let ty = value.get("type");
            if let Some(ty) = ty {
                match &ty.kind {
                    ValueKind::Map(_) | ValueKind::List(_) => {
                        extract_avro_root(file, ty, ignores, out, depth + 1);
                    }
                    _ => {}
                }
            }
            for key in ["items", "values"] {
                if let Some(inner) = value.get(key) {
                    extract_avro_root(file, inner, ignores, out, depth + 1);
                }
            }
        }
        ValueKind::List(items) => {
            for item in items {
                extract_avro_root(file, item, ignores, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn is_avro_record(value: &Value) -> bool {
    let ty = value.get("type").and_then(Value::as_str).unwrap_or("");
    ty == "record" || (ty.is_empty() && value.get("fields").is_some())
}

fn avro_short_name(raw: &str) -> String {
    raw.trim()
        .rsplit('.')
        .next()
        .unwrap_or(raw)
        .trim()
        .to_string()
}

fn avro_record_name(record: &Value, file: &str, top_level: bool) -> String {
    if let Some(name) = record.get("name").and_then(Value::as_str) {
        let short = avro_short_name(name);
        if !short.is_empty() {
            return short;
        }
    }
    if top_level {
        let path = file.replace('\\', "/");
        let base = path.rsplit('/').next().unwrap_or(path.as_str());
        let stem = strip_schema_suffix(base).trim();
        if !stem.is_empty() {
            return stem.to_string();
        }
        return "AvroRecord".to_string();
    }
    String::new()
}

/// Emit a named Avro record as a schema marker + `Record.field` nodes.
/// Returns false when the record is ignored or malformed.
fn emit_avro_record(
    file: &str,
    name: &str,
    record: &Value,
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
    depth: usize,
) -> bool {
    if depth > 32 || name.is_empty() {
        return false;
    }
    if ignores.is_ignored(record.line) {
        return false;
    }
    if let Some(name_entry) = record.get_entry("name") {
        if ignores.is_ignored(name_entry.key_line) {
            return false;
        }
    }
    out.push(ContractNode::new(
        NodeKind::JsonField,
        "avro",
        file,
        record.line,
        name.to_string(),
        "schema".to_string(),
        "object".to_string(),
    ));
    let Some(fields) = record.get("fields").and_then(Value::as_list) else {
        return true;
    };
    let mut seen = HashSet::new();
    for field in fields {
        if field.as_map().is_none() {
            continue;
        }
        let Some(name_entry) = field.get_entry("name") else {
            continue;
        };
        let Some(raw_name) = name_entry.value.as_str() else {
            continue;
        };
        let field_name = raw_name.trim();
        if field_name.is_empty() || !seen.insert(field_name.to_string()) {
            continue;
        }
        if ignores.is_ignored(field.line)
            || ignores.is_ignored(name_entry.key_line)
            || ignores.is_ignored(name_entry.value.line)
        {
            continue;
        }
        let detail = match field.get("type") {
            Some(ty) => avro_type_detail(file, ty, ignores, out, depth + 1),
            None => "unknown".to_string(),
        };
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "avro",
            file,
            field.line,
            format!("{name}.{field_name}"),
            name.to_string(),
            detail,
        ));
    }
    true
}

fn avro_type_detail(
    file: &str,
    ty: &Value,
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
    depth: usize,
) -> String {
    if depth > 32 {
        return "unknown".to_string();
    }
    match &ty.kind {
        ValueKind::Scalar(s) => avro_scalar_detail(s),
        ValueKind::Null => "null".to_string(),
        ValueKind::Bool(_) => "boolean".to_string(),
        ValueKind::List(branches) => {
            if branches.is_empty() {
                return "unknown".to_string();
            }
            let nullable = branches.iter().any(avro_branch_is_null);
            let mut base: Option<String> = None;
            for branch in branches {
                if avro_branch_is_null(branch) {
                    continue;
                }
                // Evaluate every branch so nested record declarations inside
                // any arm are still extracted; the first non-null arm wins
                // for the field's canonical detail.
                let detail = avro_type_detail(file, branch, ignores, out, depth + 1);
                if base.is_none() && detail != "null" && !detail.is_empty() {
                    base = Some(detail);
                }
            }
            let Some(base) = base else {
                return if nullable {
                    "null".to_string()
                } else {
                    "unknown".to_string()
                };
            };
            if nullable && base != "null" && !base.ends_with(" | null") {
                format!("{base} | null")
            } else {
                base
            }
        }
        ValueKind::Map(_) => avro_object_detail(file, ty, ignores, out, depth),
    }
}

fn avro_branch_is_null(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Null => true,
        ValueKind::Scalar(s) => s.trim() == "null",
        ValueKind::Map(_) => value.get("type").and_then(Value::as_str) == Some("null"),
        _ => false,
    }
}

fn avro_scalar_detail(raw: &str) -> String {
    match raw.trim() {
        "null" => "null".to_string(),
        "boolean" => "boolean".to_string(),
        "int" | "long" | "float" | "double" => "number".to_string(),
        "bytes" | "string" => "string".to_string(),
        other => {
            let short = avro_short_name(other);
            if short.is_empty() {
                "unknown".to_string()
            } else {
                short
            }
        }
    }
}

fn avro_logical_type(logical: &str) -> Option<&'static str> {
    match logical.trim() {
        "timestamp-millis"
        | "timestamp-micros"
        | "timestamp-nanos"
        | "local-timestamp-millis"
        | "local-timestamp-micros"
        | "date"
        | "time-millis"
        | "time-micros"
        | "uuid"
        | "duration" => Some("string"),
        "decimal" | "big-decimal" => Some("number"),
        _ => None,
    }
}

fn avro_object_detail(
    file: &str,
    obj: &Value,
    ignores: &IgnoreLines,
    out: &mut Vec<ContractNode>,
    depth: usize,
) -> String {
    if depth > 32 {
        return "unknown".to_string();
    }
    if let Some(logical) = obj.get("logicalType").and_then(Value::as_str) {
        if let Some(detail) = avro_logical_type(logical) {
            return detail.to_string();
        }
    }
    let Some(ty) = obj.get("type") else {
        return "unknown".to_string();
    };
    match &ty.kind {
        ValueKind::Scalar(s) => match s.trim() {
            "record" => {
                let name = avro_record_name(obj, file, false);
                if name.is_empty() {
                    return "object".to_string();
                }
                emit_avro_record(file, &name, obj, ignores, out, depth + 1);
                name
            }
            "enum" | "fixed" => "string".to_string(),
            "array" => {
                if let Some(items) = obj.get("items") {
                    let _ = avro_type_detail(file, items, ignores, out, depth + 1);
                }
                "unknown[]".to_string()
            }
            "map" => {
                if let Some(values) = obj.get("values") {
                    let _ = avro_type_detail(file, values, ignores, out, depth + 1);
                }
                "object".to_string()
            }
            "null" => "null".to_string(),
            other => avro_scalar_detail(other),
        },
        ValueKind::Map(_) | ValueKind::List(_) => {
            avro_type_detail(file, ty, ignores, out, depth + 1)
        }
        ValueKind::Null => "null".to_string(),
        ValueKind::Bool(_) => "boolean".to_string(),
    }
}
