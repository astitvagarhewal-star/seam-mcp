//! Normalized contract IR shared by all extractors and the diff engine.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NodeKind {
    /// Backend HTTP route producer, e.g. name = "GET /api/orders/*"
    Route,
    /// JSON field of a wire struct/interface, name = "Struct.field"
    JsonField,
    /// DB column producer (SQL DDL), name = "table.column", shape = "present"|"dropped"
    Column,
    /// Env/config key producer (.env, docker-compose), name = "KEY"
    EnvKey,
    /// Frontend HTTP call consumer, name = "GET /api/orders/*"
    FetchCall,
    /// Raw SQL reference consumer, name = "table.column"
    SqlRef,
    /// Env var read consumer, name = "KEY"
    EnvRead,
    /// Response body shape producer, name = "GET /api/orders/*.field" or "RouteName.field"
    ResponseShape,
}

impl NodeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            NodeKind::Route => "route",
            NodeKind::JsonField => "json_field",
            NodeKind::Column => "column",
            NodeKind::EnvKey => "env_key",
            NodeKind::FetchCall => "fetch_call",
            NodeKind::SqlRef => "sql_ref",
            NodeKind::EnvRead => "env_read",
            NodeKind::ResponseShape => "response_shape",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "route" => NodeKind::Route,
            "json_field" => NodeKind::JsonField,
            "column" => NodeKind::Column,
            "env_key" => NodeKind::EnvKey,
            "fetch_call" => NodeKind::FetchCall,
            "sql_ref" => NodeKind::SqlRef,
            "env_read" => NodeKind::EnvRead,
            "response_shape" => NodeKind::ResponseShape,
            _ => return None,
        })
    }

    pub fn is_producer(&self) -> bool {
        matches!(
            self,
            NodeKind::Route | NodeKind::Column | NodeKind::EnvKey | NodeKind::ResponseShape
        )
    }
}

/// One extracted contract node (producer or consumer) anchored to a file:line.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContractNode {
    pub id: String,
    pub kind: NodeKind,
    pub lang: String,
    pub file: String,
    pub line: u32,
    pub name: String,
    pub shape: String,
    pub detail: String,
}

/// Max byte length of a node `name` (identifier / route / key) kept in the IR
/// and in any MCP payload. Guards against prompt injection via huge identifiers.
pub const MAX_NAME_BYTES: usize = 256;
/// Max byte length of a node `shape`.
pub const MAX_SHAPE_BYTES: usize = 64;
/// Max byte length of a node `detail` (type / snippet).
pub const MAX_DETAIL_BYTES: usize = 1024;

/// Strip ASCII control characters (keeping `\n` and `\t`) and truncate to
/// `max` bytes at a char boundary. Applied to every string that can end up in
/// an MCP response payload or in SQLite, so untrusted repo files cannot inject
/// control sequences or unbounded snippets.
pub fn sanitize_text(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max));
    for c in s.chars() {
        if c.is_control() && c != '\n' && c != '\t' {
            continue;
        }
        if out.len() + c.len_utf8() > max {
            break;
        }
        out.push(c);
    }
    out
}

impl ContractNode {
    pub fn new(
        kind: NodeKind,
        lang: &str,
        file: &str,
        line: u32,
        name: String,
        shape: String,
        detail: String,
    ) -> Self {
        let name = sanitize_text(&name, MAX_NAME_BYTES);
        let id = format!("{}:{}:{}:{}", kind.as_str(), file, line, name);
        ContractNode {
            id,
            kind,
            lang: sanitize_text(lang, MAX_SHAPE_BYTES),
            file: sanitize_text(file, MAX_NAME_BYTES),
            line,
            name,
            shape: sanitize_text(&shape, MAX_SHAPE_BYTES),
            detail: sanitize_text(&detail, MAX_DETAIL_BYTES),
        }
    }

    pub fn node_ref(&self) -> NodeRef {
        NodeRef {
            file: self.file.clone(),
            line: self.line,
            name: self.name.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MismatchKind {
    MissingEndpoint,
    FieldRemoved,
    TypeMismatch,
    SchemaColumnDrift,
    MissingEnvKey,
    OrphanEnvVar,
}

impl MismatchKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            MismatchKind::MissingEndpoint => "MISSING_ENDPOINT",
            MismatchKind::FieldRemoved => "FIELD_REMOVED",
            MismatchKind::TypeMismatch => "TYPE_MISMATCH",
            MismatchKind::SchemaColumnDrift => "SCHEMA_COLUMN_DRIFT",
            MismatchKind::MissingEnvKey => "MISSING_ENV_KEY",
            MismatchKind::OrphanEnvVar => "ORPHAN_ENV_VAR",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Error,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeRef {
    pub file: String,
    pub line: u32,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mismatch {
    pub kind: MismatchKind,
    pub severity: Severity,
    pub message: String,
    pub producer: Option<NodeRef>,
    pub consumer: Option<NodeRef>,
}

/// Normalize a route path into segments; dynamic segments (`{id}`, `${id}`,
/// `:id`, `<id>`, `[id]`, `[...slug]`, `*`) become `*`. Query strings and
/// fragments are stripped so `/api/orders?x=1` matches `/api/orders`.
pub fn normalize_route_path(path: &str) -> Vec<String> {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    path.split('/')
        .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'' || c == '`'))
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with('{')
                || s.starts_with('$')
                || s.starts_with(':')
                || s.starts_with('<')
                || s.starts_with('[')
                || s.starts_with('*')
            {
                "*".to_string()
            } else {
                s.to_string()
            }
        })
        .collect()
}

/// Split a string into normalized lowercase identifier words (camel/snake/kebab
/// aware). Used for Serde `rename_all` and rename-case comparisons.
pub fn identifier_words(s: &str) -> Vec<String> {
    split_identifier_words(s)
}

/// Canonical snake_case form of an identifier (`emailAddress` →
/// `email_address`). Used only as a conservative fallback when matching DB
/// columns across Prisma/SQL naming conventions.
pub fn to_snake_case(s: &str) -> String {
    split_identifier_words(s).join("_")
}

/// Split an identifier into lowercase words on `_`/`-` and camel/Pascal case
/// boundaries. `userId` → `["user","id"]`, `URLPath` → `["url","path"]`.
fn split_identifier_words(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut words = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '-' || c == ' ' {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let prev = if i > 0 { Some(chars[i - 1]) } else { None };
        let next = chars.get(i + 1).copied();
        let boundary = c.is_uppercase()
            && prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit())
            || c.is_uppercase()
                && prev.is_some_and(|p| p.is_uppercase())
                && next.is_some_and(|n| n.is_lowercase());
        if boundary && !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// Apply a Serde `#[serde(rename_all = "...")]` convention to a field name.
/// Unknown styles return the field unchanged.
pub fn apply_rename_all(field: &str, style: &str) -> String {
    let words = split_identifier_words(field);
    if words.is_empty() {
        return field.to_string();
    }
    let capitalize = |w: &str| -> String {
        let mut c = w.chars();
        match c.next() {
            Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    };
    match style.trim() {
        "lowercase" => words.concat(),
        "UPPERCASE" | "SCREAMING_SNAKE_CASE" | "SCREAMING-KEBAB-CASE" => {
            let joined = if style.contains("KEBAB") {
                words.join("-")
            } else {
                words.join("_")
            };
            joined.to_uppercase()
        }
        "PascalCase" => words.iter().map(|w| capitalize(w)).collect(),
        "camelCase" => {
            let mut out = words[0].clone();
            for w in words.iter().skip(1) {
                out.push_str(&capitalize(w));
            }
            out
        }
        "snake_case" => words.join("_"),
        "kebab-case" => words.join("-"),
        _ => field.to_string(),
    }
}

pub fn route_path_matches(producer: &[String], consumer: &[String]) -> bool {
    producer.len() == consumer.len()
        && producer
            .iter()
            .zip(consumer.iter())
            .all(|(a, b)| a == "*" || b == "*" || a == b)
}

/// Cross-language canonical wire type. Extraction normalizes every language's
/// spelling of primitives, arrays, maps, and nullability/optionality
/// (`Option<T>`, `T | null`, `T | undefined`, SQL `NULL`, Go `*T`) into one of
/// these variants, so the diff engine compares canonical IR nodes — never
/// language-specific strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CanonicalType {
    Null,
    Boolean,
    Number,
    String,
    Array,
    Object,
    Unknown,
}

/// Decide whether a quote character begins a quoted string/char literal rather
/// than a Rust lifetime (`'a`, `'_`, `'static`). Without this distinction
/// `Cow<'_, str>` is misparsed as an unterminated quote.
fn is_type_quote_start(s: &str, idx: usize, ch: char) -> bool {
    match ch {
        '"' | '`' => true,
        '\'' => {
            let rest = &s[idx + 1..];
            if rest.starts_with('\'') || rest.starts_with('\\') {
                return true;
            }
            let ident_len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            ident_len > 0 && rest[ident_len..].starts_with('\'')
        }
        _ => false,
    }
}

/// Split `s` on `sep` only at bracket/quote depth zero. Used by the canonical
/// type normalizers so `Array<string | null>` and `(A | B)[]` are not split
/// across nested delimiters.
fn split_top_level(s: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' | '`' if is_type_quote_start(s, idx, ch) => quote = Some(ch),
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            c if c == sep && depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Strip a single outer pair of balanced parentheses, if the whole expression
/// is wrapped.
fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut closes_at_end = false;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        closes_at_end = i + 1 == t.len();
                        break;
                    }
                }
                _ => {}
            }
        }
        if depth != 0 || !closes_at_end {
            return t;
        }
        s = &t[1..t.len() - 1];
    }
}

/// If `s` is `<head><open><inner><close>` with balanced outer delimiters,
/// return `(head, inner)`. Malformed/unbalanced strings return `None`.
fn generic_parts(s: &str, open: char, close: char) -> Option<(&str, &str)> {
    let t = s.trim();
    let open_idx = t.find(open)?;
    if !t.ends_with(close) {
        return None;
    }
    let head = t[..open_idx].trim();
    if head.is_empty() {
        return None;
    }
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (rel, ch) in t[open_idx..].char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        let abs_idx = open_idx + rel;
        match ch {
            '"' | '\'' | '`' if is_type_quote_start(t, abs_idx, ch) => quote = Some(ch),
            c if c == open => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 && abs_idx + close.len_utf8() != t.len() {
                    return None;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let inner = &t[open_idx + open.len_utf8()..t.len() - close.len_utf8()];
    Some((head, inner))
}

/// Last path segment of a possibly module-qualified type head:
/// `uuid::Uuid` → `Uuid`, `typing.Optional` → `Optional`.
fn last_type_segment(head: &str) -> &str {
    let h = head.trim();
    let h = h.rsplit("::").next().unwrap_or(h);
    h.rsplit('.').next().unwrap_or(h).trim()
}

fn type_head_name(s: &str, open: char, close: char) -> &str {
    match generic_parts(s, open, close) {
        Some((head, _)) => last_type_segment(head),
        None => last_type_segment(s),
    }
}

/// Strip Rust reference/lifetime/mut prefixes: `&'a mut T` → `T`.
fn strip_rust_refs(mut s: &str) -> &str {
    loop {
        let before = s;
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix('&') {
            s = rest;
        } else if let Some(rest) = s.strip_prefix("mut ") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix('\'') {
            let end = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            s = &rest[end..];
        }
        if s == before {
            return s.trim();
        }
    }
}

impl CanonicalType {
    pub fn as_str(&self) -> &'static str {
        match self {
            CanonicalType::Null => "null",
            CanonicalType::Boolean => "boolean",
            CanonicalType::Number => "number",
            CanonicalType::String => "string",
            CanonicalType::Array => "array",
            CanonicalType::Object => "object",
            CanonicalType::Unknown => "unknown",
        }
    }

    /// Normalize a raw per-language type annotation into the canonical type.
    pub fn from_lang(lang: &str, raw: &str) -> CanonicalType {
        match lang {
            "rust" => CanonicalType::from_rust(raw),
            "python" => CanonicalType::from_python(raw),
            "go" => CanonicalType::from_go(raw),
            "kotlin" => CanonicalType::from_kotlin(raw),
            "swift" => CanonicalType::from_swift(raw),
            "sql" | "prisma" => CanonicalType::from_sql(raw),
            _ => CanonicalType::from_ts(raw),
        }
    }

    /// Kotlin/JVM: strip nullable `?` and generics to the head type;
    /// `List`/`Set`/`Array`/`Map` and the JVM primitive/wrapper families.
    pub fn from_kotlin(raw: &str) -> CanonicalType {
        let t = raw.trim();
        let head: String = t
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
            .collect();
        let head = head.rsplit('.').next().unwrap_or("");
        match head {
            "String" | "CharSequence" | "Char" | "Uuid" => CanonicalType::String,
            "Boolean" => CanonicalType::Boolean,
            "Int" | "Long" | "Short" | "Byte" | "Double" | "Float" | "Number" | "BigDecimal"
            | "BigInteger" => CanonicalType::Number,
            "List" | "MutableList" | "Set" | "MutableSet" | "Array" | "Collection" | "Iterable"
            | "Sequence" => CanonicalType::Array,
            "Map" | "MutableMap" | "HashMap" | "LinkedHashMap" => CanonicalType::Object,
            "Any" | "Object" => CanonicalType::Object,
            "Unit" | "Nothing" => CanonicalType::Null,
            _ => CanonicalType::Unknown,
        }
    }

    /// Swift/Apple: unwrap optionality (`?`/`!`/`Optional<T>`), collection sugar
    /// (`[T]` arrays, `[K: V]` dictionaries) and generics to the head type; map
    /// the Swift primitive/collection families. Optionality is a `Nullability`
    /// concern, so the canonical wire type strips the markers.
    pub fn from_swift(raw: &str) -> CanonicalType {
        let mut t = raw.trim();

        if let Some((head, inner)) = generic_parts(t, '<', '>') {
            let name = last_type_segment(head);
            if matches!(name, "Optional" | "ImplicitlyUnwrappedOptional") {
                t = inner.trim();
            }
        }

        loop {
            if let Some(stripped) = t.strip_suffix('?') {
                t = stripped.trim_end();
            } else if let Some(stripped) = t.strip_suffix('!') {
                t = stripped.trim_end();
            } else {
                break;
            }
        }

        if let Some(rest) = t.strip_prefix('[') {
            let mut depth = 1i32;
            let mut dictionary = false;
            for b in rest.bytes() {
                match b {
                    b'[' | b'(' | b'<' => depth += 1,
                    b']' | b')' | b'>' => {
                        if depth > 0 {
                            depth -= 1;
                        }
                        if depth == 0 {
                            break;
                        }
                    }
                    b':' if depth == 1 => dictionary = true,
                    _ => {}
                }
            }
            return if dictionary {
                CanonicalType::Object
            } else {
                CanonicalType::Array
            };
        }

        let head: String = t
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
            .collect();
        let head = head.rsplit('.').next().unwrap_or("");
        match head {
            "String" | "Substring" | "Character" | "Uuid" | "UUID" | "Date" | "URL" | "Data"
            | "NSString" => CanonicalType::String,
            "Bool" | "ObjCBool" => CanonicalType::Boolean,
            "Int" | "Int8" | "Int16" | "Int32" | "Int64" | "UInt" | "UInt8" | "UInt16"
            | "UInt32" | "UInt64" | "Double" | "Float" | "Float16" | "CGFloat" | "Decimal"
            | "NSNumber" | "NSInteger" => CanonicalType::Number,
            "Array" | "ContiguousArray" | "Set" | "NSArray" | "OrderedSet" => CanonicalType::Array,
            "Dictionary" | "NSDictionary" | "Map" => CanonicalType::Object,
            "Any" | "AnyObject" | "AnyHashable" | "NSObject" => CanonicalType::Object,
            "NSNull" | "Void" => CanonicalType::Null,
            _ => CanonicalType::Unknown,
        }
    }

    /// Rust: unwrap `Option<...>`/`Box`/`Arc`/`Rc` (nested), strip `&`; `Vec<_>`/
    /// `[_]`/`HashSet`/`BTreeSet`/`VecDeque` → array; `HashMap`/`BTreeMap` →
    /// object; primitives → scalar.
    pub fn from_rust(ty: &str) -> CanonicalType {
        let mut t = ty.trim();
        // Unwrap `&`/`&mut`/lifetimes, transparent wrappers, and `Cow`.
        loop {
            let stripped = strip_rust_refs(t);
            if stripped != t {
                t = stripped;
                continue;
            }
            if let Some((head, inner)) = generic_parts(t, '<', '>') {
                let name = last_type_segment(head);
                match name {
                    "Option" | "Box" | "Arc" | "Rc" | "Pin" | "RefCell" | "Mutex" | "RwLock"
                    | "Cell" => {
                        t = inner.trim();
                        continue;
                    }
                    "Cow" => {
                        let picked = split_top_level(inner, ',')
                            .into_iter()
                            .map(str::trim)
                            .find(|a| !a.is_empty() && !a.starts_with('\''));
                        if let Some(p) = picked {
                            t = p;
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            break;
        }
        if t.starts_with('[') {
            return CanonicalType::Array;
        }
        let head_name = type_head_name(t, '<', '>');
        match head_name {
            "Vec" | "VecDeque" | "HashSet" | "BTreeSet" | "LinkedList" | "BinaryHeap"
            | "SmallVec" => return CanonicalType::Array,
            "HashMap" | "BTreeMap" | "IndexMap" | "Map" => return CanonicalType::Object,
            "DateTime" | "NaiveDateTime" | "NaiveDate" | "NaiveTime" => {
                return CanonicalType::String
            }
            _ => {}
        }
        match head_name {
            "String" | "str" | "CString" | "CStr" | "char" | "Uuid" | "Ulid" | "SystemTime"
            | "Instant" => CanonicalType::String,
            "bool" => CanonicalType::Boolean,
            "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64"
            | "u128" | "usize" | "f32" | "f64" | "Decimal" | "BigDecimal" => CanonicalType::Number,
            "()" | "None" | "Option" | "null" | "Null" => CanonicalType::Null,
            "Value" | "JsonValue" | "Object" => CanonicalType::Object,
            _ => CanonicalType::Unknown,
        }
    }

    /// TypeScript/JS: unions split on `|`; `null`/`undefined`/`void` members are
    /// dropped (optionality is not a wire type); `T[]`/`Array<T>`/`ReadonlyArray<T>`
    /// and tuples → array; string/number literal unions → scalar.
    pub fn from_ts(ty: &str) -> CanonicalType {
        Self::from_ts_inner(ty.trim(), 0)
    }

    fn from_ts_inner(ty: &str, depth: u32) -> CanonicalType {
        if depth > 256 {
            return CanonicalType::Unknown;
        }
        let base = strip_outer_parens(ty);
        // Split only top-level `|` so `Array<string | null>` and
        // `(string | null)[]` are not misclassified.
        let union_parts = split_top_level(base, '|');
        if union_parts.len() > 1 {
            if let Some(member) = union_parts
                .iter()
                .map(|p| p.trim())
                .find(|p| !p.is_empty() && !matches!(*p, "null" | "undefined" | "void"))
            {
                return Self::from_ts_inner(member, depth + 1);
            }
            return CanonicalType::Null;
        }
        let mut base = base;
        // unwrap transparent wrappers such as `Readonly<T>` (nested)
        loop {
            let next = strip_outer_parens(base);
            if next != base {
                base = next;
                let parts = split_top_level(base, '|');
                if parts.len() > 1 {
                    return Self::from_ts_inner(base, depth + 1);
                }
            }
            let Some((head, inner)) = generic_parts(base, '<', '>') else {
                break;
            };
            let name = last_type_segment(head);
            match name {
                "Array" | "ReadonlyArray" => return CanonicalType::Array,
                "Record" | "record" => return CanonicalType::Object,
                "Readonly" | "NonNullable" | "Required" | "Partial" | "Awaited" => {
                    base = inner.trim();
                    continue;
                }
                _ => break,
            }
        }
        if base.ends_with("[]")
            || (base.starts_with('[') && base.ends_with(']'))
            || matches!(base, "Array" | "ReadonlyArray")
        {
            return CanonicalType::Array;
        }
        if base.starts_with("Record<") || base.starts_with("record<") {
            return CanonicalType::Object;
        }
        if (base.starts_with('"') && base.ends_with('"') && base.len() >= 2)
            || (base.starts_with('\'') && base.ends_with('\'') && base.len() >= 2)
            || (base.starts_with('`') && base.ends_with('`') && base.len() >= 2)
        {
            return CanonicalType::String;
        }
        if !base.is_empty()
            && (base.chars().all(|c| c.is_ascii_digit())
                || base
                    .strip_prefix('-')
                    .is_some_and(|r| !r.is_empty() && r.parse::<f64>().is_ok())
                || (base.contains('.')
                    && base.chars().all(|c| c.is_ascii_digit() || c == '.')
                    && base.chars().any(|c| c.is_ascii_digit())))
        {
            return CanonicalType::Number;
        }
        match base {
            "string" | "String" | "Date" | "RegExp" => CanonicalType::String,
            "number" | "bigint" | "Number" => CanonicalType::Number,
            "boolean" | "Boolean" | "true" | "false" => CanonicalType::Boolean,
            "object" | "Record" | "{}" => CanonicalType::Object,
            "null" | "undefined" | "void" => CanonicalType::Null,
            "unknown" | "any" | "never" => CanonicalType::Unknown,
            _ => CanonicalType::Unknown,
        }
    }

    /// Python: `Optional[X]` / `Union[X, None]` / `X | None` → X; list/tuple/
    /// set/Sequence → array; dict/Mapping → object; str/int/float/bool → scalar.
    pub fn from_python(ty: &str) -> CanonicalType {
        let mut t = ty.trim();
        for _ in 0..4096 {
            let before = t;
            t = t.trim();
            if let Some((head, inner)) = generic_parts(t, '[', ']') {
                match last_type_segment(head) {
                    "Optional" => {
                        t = inner.trim();
                        if t != before {
                            continue;
                        }
                    }
                    "Annotated" => {
                        if let Some(first) = split_top_level(inner, ',').first() {
                            let first = first.trim();
                            if !first.is_empty() {
                                t = first;
                                if t != before {
                                    continue;
                                }
                            }
                        }
                    }
                    "Union" => {
                        let picked = split_top_level(inner, ',')
                            .into_iter()
                            .map(str::trim)
                            .find(|p| !p.is_empty() && *p != "None" && *p != "NoneType");
                        match picked {
                            Some(p) => {
                                t = p;
                                if t != before {
                                    continue;
                                }
                            }
                            None => {
                                if inner.split(',').any(|p| p.trim() == "None") {
                                    return CanonicalType::Null;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            let parts = split_top_level(t, '|');
            if parts.len() > 1 {
                if let Some(p) = parts
                    .iter()
                    .map(|p| p.trim())
                    .find(|p| !p.is_empty() && !matches!(*p, "None" | "NoneType"))
                {
                    if p != t {
                        t = p;
                        continue;
                    }
                } else {
                    return CanonicalType::Null;
                }
            }
            if t == before {
                break;
            }
        }
        if t.ends_with("[]") {
            return CanonicalType::Array;
        }
        let head_name = type_head_name(t, '[', ']');
        const LISTY: [&str; 15] = [
            "list",
            "List",
            "tuple",
            "Tuple",
            "set",
            "Set",
            "frozenset",
            "FrozenSet",
            "Sequence",
            "MutableSequence",
            "Iterable",
            "Collection",
            "Deque",
            "deque",
            "AbstractSet",
        ];
        const DICTY: [&str; 8] = [
            "dict",
            "Dict",
            "Mapping",
            "MutableMapping",
            "OrderedDict",
            "DefaultDict",
            "ChainMap",
            "TypedDict",
        ];
        if LISTY.contains(&head_name) {
            return CanonicalType::Array;
        }
        if DICTY.contains(&head_name) {
            return CanonicalType::Object;
        }
        match head_name {
            "str" | "String" | "StrictStr" | "constr" | "datetime" | "date" | "time" | "UUID"
            | "AnyUrl" | "HttpUrl" | "EmailStr" | "Path" | "PurePath" | "bytes" | "bytearray" => {
                CanonicalType::String
            }
            "bool" | "StrictBool" | "conbool" => CanonicalType::Boolean,
            "int" | "float" | "Decimal" | "complex" | "Fraction" | "StrictInt" | "StrictFloat"
            | "conint" | "confloat" => CanonicalType::Number,
            "None" | "NoneType" => CanonicalType::Null,
            _ => CanonicalType::Unknown,
        }
    }

    /// Go: strip pointer `*T`; `[]T` → array (`[]byte` → string in JSON);
    /// `map[k]v` → object; primitives.
    pub fn from_go(ty: &str) -> CanonicalType {
        let t = ty.trim().trim_start_matches('*').trim();
        if t == "[]byte" || t == "json.RawMessage" {
            return CanonicalType::String;
        }
        if t.starts_with("[]") {
            return CanonicalType::Array;
        }
        if t.starts_with("map[") {
            return CanonicalType::Object;
        }
        if t.starts_with("struct") || t == "interface{}" || t == "any" {
            return CanonicalType::Object;
        }
        match t {
            "string" | "time.Time" | "uuid.UUID" | "sql.NullString" | "sql.NullTime" => {
                CanonicalType::String
            }
            "bool" | "sql.NullBool" => CanonicalType::Boolean,
            "int" | "int8" | "int16" | "int32" | "int64" | "uint" | "uint8" | "uint16"
            | "uint32" | "uint64" | "uintptr" | "float32" | "float64" | "byte" | "rune"
            | "json.Number" | "decimal.Decimal" | "big.Int" | "big.Float" | "big.Rat"
            | "sql.NullInt16" | "sql.NullInt32" | "sql.NullInt64" | "sql.NullFloat64" => {
                CanonicalType::Number
            }
            "nil" => CanonicalType::Null,
            "struct{}" | "object" => CanonicalType::Object,
            _ => CanonicalType::Unknown,
        }
    }

    /// SQL DDL / Prisma column types: first token decides; `NULL` → null.
    pub fn from_sql(ty: &str) -> CanonicalType {
        // strip quoting, a `(...)` size/precision suffix, and Prisma's optional
        // `?` suffix before matching
        let first = ty
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches('"')
            .trim_end_matches('?')
            .split('(')
            .next()
            .unwrap_or("")
            .to_lowercase();
        match first.as_str() {
            "null" => CanonicalType::Null,
            "bool" | "boolean" => CanonicalType::Boolean,
            "int" | "integer" | "int2" | "int4" | "int8" | "bigint" | "smallint" | "tinyint"
            | "mediumint" | "serial" | "bigserial" | "smallserial" | "real" | "float"
            | "float4" | "float8" | "double" | "numeric" | "decimal" | "money" => {
                CanonicalType::Number
            }
            "text" | "varchar" | "char" | "character" | "string" | "uuid" | "citext"
            | "timestamp" | "timestamptz" | "datetime" | "date" | "time" | "timetz"
            | "interval" | "bytea" | "bytes" | "blob" | "inet" | "cidr" | "macaddr" | "xml" => {
                CanonicalType::String
            }
            "json" | "jsonb" => CanonicalType::Object,
            _ if first.ends_with("[]") => CanonicalType::Array,
            _ => CanonicalType::Unknown,
        }
    }
}

/// Indicates whether a field/column is required or optional/nullable.
/// Used for cross-language nullability severity tiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nullability {
    /// Field/column is always present (NOT NULL / non-optional)
    Required,
    /// Field/column may be absent or null (NULL / optional)
    Optional,
}

impl std::fmt::Display for Nullability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Nullability::Required => write!(f, "required"),
            Nullability::Optional => write!(f, "optional"),
        }
    }
}

impl Nullability {
    /// Determine nullability from language-specific type annotation.
    /// This is a simplified heuristic; actual extraction may need refinement.
    pub fn from_type_annotation(lang: &str, ty: &str) -> Nullability {
        match lang {
            "rust" => {
                // Option<T> is optional, T not wrapped in Option is required
                let t = strip_rust_refs(ty.trim());
                if type_head_name(t, '<', '>') == "Option" {
                    Nullability::Optional
                } else {
                    Nullability::Required
                }
            }
            "typescript" | "ts" | "js" | "proto" => {
                let t = ty.trim();
                // Union with null/undefined is optional. Only inspect top-level
                // union members so `Array<string | null>` stays required.
                // (Protobuf optional/oneof fields are normalized to `T | null`.)
                if t.starts_with('?')
                    || t.starts_with("optional ")
                    || split_top_level(t, '|')
                        .into_iter()
                        .map(str::trim)
                        .any(|p| matches!(p, "null" | "undefined" | "void"))
                {
                    Nullability::Optional
                } else {
                    Nullability::Required
                }
            }
            "python" => {
                let mut t = ty.trim();
                // Unwrap Annotated[...] wrappers before checking nullability.
                while let Some((head, inner)) = generic_parts(t, '[', ']') {
                    if last_type_segment(head) == "Annotated" {
                        if let Some(first) = split_top_level(inner, ',').first() {
                            let first = first.trim();
                            if first.is_empty() {
                                break;
                            }
                            t = first;
                            continue;
                        }
                    }
                    break;
                }
                let is_optional = match generic_parts(t, '[', ']') {
                    Some((head, inner)) => match last_type_segment(head) {
                        "Optional" => true,
                        "Union" => split_top_level(inner, ',')
                            .into_iter()
                            .map(str::trim)
                            .any(|p| matches!(p, "None" | "NoneType")),
                        _ => false,
                    },
                    None => false,
                };
                if is_optional
                    || split_top_level(t, '|')
                        .into_iter()
                        .map(str::trim)
                        .any(|p| matches!(p, "None" | "NoneType"))
                {
                    Nullability::Optional
                } else {
                    Nullability::Required
                }
            }
            "go" => {
                let t = ty.trim();
                // *T is optional, T is required
                if t.starts_with('*') {
                    Nullability::Optional
                } else {
                    Nullability::Required
                }
            }
            "kotlin" | "swift" => {
                // `String?` / `List<T>?` / `[Item]?` are nullable; no `?` means required.
                if ty.trim().contains('?') {
                    Nullability::Optional
                } else {
                    Nullability::Required
                }
            }
            "prisma" => {
                // Prisma model fields are required unless suffixed with `?`.
                if ty.trim().ends_with('?') {
                    Nullability::Optional
                } else {
                    Nullability::Required
                }
            }
            "sql" => {
                let t = ty.to_lowercase();
                // NOT NULL columns are required, otherwise optional
                if t.contains("not null") {
                    Nullability::Required
                } else {
                    Nullability::Optional
                }
            }
            _ => Nullability::Required,
        }
    }
}

/// Severity tier for nullability mismatches between layers.
/// A Breaking mismatch indicates a data-contract violation that could cause runtime errors.
/// A Warning indicates a potential issue but not a hard contract violation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NullabilitySeverity {
    /// Backend required, frontend optional: may cause runtime nulls where not expected
    /// This is a breaking change that can cause runtime errors
    Breaking,
    /// Backend optional, frontend required: defensive, handles missing values
    /// Or same layer comparison (informational)
    Warning,
}

impl NullabilitySeverity {
    /// Determine the severity of a nullability mismatch between backend and frontend types.
    /// Backend is the producer (source of truth), frontend is the consumer.
    pub fn from_nullability(backend: Nullability, frontend: Nullability) -> Option<Self> {
        match (backend, frontend) {
            // Backend requires non-null, frontend accepts null: breaking
            // Client code may not handle null case properly
            (Nullability::Required, Nullability::Optional) => Some(NullabilitySeverity::Breaking),
            // Backend allows null, frontend requires non-null: warning
            // Client code handles nulls correctly (defensive)
            (Nullability::Optional, Nullability::Required) => Some(NullabilitySeverity::Warning),
            // Same nullability: no issue
            (Nullability::Required, Nullability::Required) => None,
            (Nullability::Optional, Nullability::Optional) => None,
        }
    }
}

/// Convert a name to canonical form for cross-language matching.
/// Handles snake_case, camelCase, PascalCase, kebab-case -> all become snake_case lowercase.
/// This allows matching `user_id` (Python/SQL), `userId` (TS), and `UserID` (Go).
pub fn canonical_name(name: &str) -> String {
    split_identifier_words(name).join("_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canonical_name_snake_case() {
        assert_eq!(canonical_name("user_id"), "user_id");
        assert_eq!(canonical_name("total_amount"), "total_amount");
        assert_eq!(canonical_name("api_key_id"), "api_key_id");
    }

    #[test]
    fn test_canonical_name_camel_case() {
        assert_eq!(canonical_name("userId"), "user_id");
        assert_eq!(canonical_name("totalAmount"), "total_amount");
        assert_eq!(canonical_name("apiKeyId"), "api_key_id");
    }

    #[test]
    fn test_canonical_name_pascal_case() {
        assert_eq!(canonical_name("UserID"), "user_id");
        assert_eq!(canonical_name("TotalAmount"), "total_amount");
        assert_eq!(canonical_name("APIKey"), "api_key");
        assert_eq!(canonical_name("OAuthToken"), "o_auth_token");
        assert_eq!(canonical_name("UserID"), "user_id");
    }

    #[test]
    fn test_canonical_name_mixed() {
        assert_eq!(canonical_name("getUserById"), "get_user_by_id");
        assert_eq!(canonical_name("Total_Amount"), "total_amount");
        assert_eq!(canonical_name("user-id"), "user_id");
    }
}
