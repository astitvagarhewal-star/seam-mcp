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
            "sql" | "prisma" => CanonicalType::from_sql(raw),
            _ => CanonicalType::from_ts(raw),
        }
    }

    /// Rust: unwrap `Option<...>`/`Box`/`Arc`/`Rc` (nested), strip `&`; `Vec<_>`/
    /// `[_]`/`HashSet`/`BTreeSet`/`VecDeque` → array; `HashMap`/`BTreeMap` →
    /// object; primitives → scalar.
    pub fn from_rust(ty: &str) -> CanonicalType {
        let mut t = ty.trim().trim_start_matches('&').trim();
        loop {
            let unwrapped = [
                "Option<",
                "Box<",
                "Arc<",
                "Rc<",
                "std::option::Option<",
                "core::option::Option<",
                "std::boxed::Box<",
            ]
            .iter()
            .find_map(|prefix| {
                t.strip_prefix(prefix)
                    .and_then(|x| x.strip_suffix('>'))
                    .map(str::trim)
            });
            match unwrapped {
                Some(inner) => t = inner,
                None => break,
            }
        }
        if t.starts_with("Vec<")
            || t.starts_with('[')
            || t.starts_with("HashSet<")
            || t.starts_with("BTreeSet<")
            || t.starts_with("VecDeque<")
            || t.starts_with("LinkedList<")
        {
            return CanonicalType::Array;
        }
        if t.starts_with("HashMap<") || t.starts_with("BTreeMap<") {
            return CanonicalType::Object;
        }
        match t {
            "String" | "str" | "CString" | "CStr" | "Box<str>" | "char" | "Uuid" => {
                CanonicalType::String
            }
            "bool" => CanonicalType::Boolean,
            "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64"
            | "u128" | "usize" | "f32" | "f64" => CanonicalType::Number,
            "()" | "None" | "Option" => CanonicalType::Null,
            _ => CanonicalType::Unknown,
        }
    }

    /// TypeScript/JS: unions split on `|`; `null`/`undefined`/`void` members are
    /// dropped (optionality is not a wire type); `T[]`/`Array<T>`/`ReadonlyArray<T>`
    /// and tuples → array; string/number literal unions → scalar.
    pub fn from_ts(ty: &str) -> CanonicalType {
        let ty = ty.trim();
        let base = ty
            .split('|')
            .map(|p| p.trim())
            .find(|p| !p.is_empty() && *p != "null" && *p != "undefined" && *p != "void");
        let Some(base) = base else {
            return CanonicalType::Null;
        };
        let mut base = base.trim();
        // unwrap simple transparent wrappers such as `Readonly<T>`
        for wrapper in ["Readonly<", "ReadonlyArray<", "Array<"] {
            if let Some(inner) = base.strip_prefix(wrapper).and_then(|x| x.strip_suffix('>')) {
                if wrapper == "ReadonlyArray<" || wrapper == "Array<" {
                    return CanonicalType::Array;
                }
                base = inner.trim();
            }
        }
        base = base.trim_start_matches('(').trim_end_matches(')').trim();
        if base.ends_with("[]")
            || base.starts_with("Array<")
            || base.starts_with("ReadonlyArray<")
            || (base.starts_with('[') && base.ends_with(']'))
        {
            return CanonicalType::Array;
        }
        if base.starts_with("Record<") || base.starts_with("record<") {
            return CanonicalType::Object;
        }
        if (base.starts_with('"') && base.ends_with('"'))
            || (base.starts_with('\'') && base.ends_with('\''))
            || base.starts_with('`') && base.ends_with('`')
        {
            return CanonicalType::String;
        }
        if base.chars().all(|c| c.is_ascii_digit()) && !base.is_empty() {
            return CanonicalType::Number;
        }
        match base {
            "string" | "String" | "Date" => CanonicalType::String,
            "number" | "bigint" | "Number" => CanonicalType::Number,
            "boolean" | "Boolean" => CanonicalType::Boolean,
            "object" | "Record" | "{}" => CanonicalType::Object,
            "null" => CanonicalType::Null,
            _ => CanonicalType::Unknown,
        }
    }

    /// Python: `Optional[X]` / `Union[X, None]` / `X | None` → X; list/tuple/
    /// set/Sequence → array; dict/Mapping → object; str/int/float/bool → scalar.
    pub fn from_python(ty: &str) -> CanonicalType {
        let mut t = ty.trim();
        loop {
            let mut changed = false;
            for prefix in ["Optional[", "typing.Optional["] {
                if let Some(inner) = t.strip_prefix(prefix).and_then(|x| x.strip_suffix(']')) {
                    t = inner.trim();
                    changed = true;
                    break;
                }
            }
            if !changed {
                for prefix in ["Union[", "typing.Union["] {
                    if let Some(inner) = t.strip_prefix(prefix).and_then(|x| x.strip_suffix(']')) {
                        if let Some(first) = inner
                            .split(',')
                            .map(str::trim)
                            .find(|p| *p != "None" && !p.is_empty())
                        {
                            t = first;
                            changed = true;
                            break;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // Annotated[T, Field(...)] -> T
        for prefix in ["Annotated[", "typing.Annotated["] {
            if let Some(inner) = t.strip_prefix(prefix).and_then(|x| x.strip_suffix(']')) {
                if let Some(first) = inner.split(',').next() {
                    t = first.trim();
                }
            }
        }
        // union: drop None members
        if t.contains('|') {
            if let Some(first) = t
                .split('|')
                .map(|p| p.trim())
                .find(|p| *p != "None" && !p.is_empty())
            {
                t = first;
            } else {
                return CanonicalType::Null;
            }
        }
        const LISTY: [&str; 10] = [
            "list",
            "List",
            "tuple",
            "Tuple",
            "set",
            "Set",
            "Sequence",
            "Iterable",
            "FrozenSet",
            "frozenset",
        ];
        const DICTY: [&str; 4] = ["dict", "Dict", "Mapping", "MutableMapping"];
        if LISTY.iter().any(|p| t.starts_with(p)) || t.ends_with("[]") {
            return CanonicalType::Array;
        }
        if DICTY.iter().any(|p| t.starts_with(p)) {
            return CanonicalType::Object;
        }
        match t.split('[').next().unwrap_or(t).trim() {
            "str" | "datetime" | "date" | "time" | "UUID" | "AnyUrl" => CanonicalType::String,
            "bool" => CanonicalType::Boolean,
            "int" | "float" | "Decimal" | "complex" => CanonicalType::Number,
            "None" => CanonicalType::Null,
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
        match t {
            "string" => CanonicalType::String,
            "bool" => CanonicalType::Boolean,
            "int" | "int8" | "int16" | "int32" | "int64" | "uint" | "uint8" | "uint16"
            | "uint32" | "uint64" | "uintptr" | "float32" | "float64" | "byte" | "rune" => {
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
                let t = ty.trim();
                if t.starts_with("Option<") {
                    Nullability::Optional
                } else {
                    Nullability::Required
                }
            }
            "typescript" | "ts" | "js" | "proto" => {
                let t = ty.trim();
                // Union with null/undefined is optional (Protobuf optional/oneof
                // fields are normalized to `T | null` by the extractor)
                if t.contains("| null") || t.contains("| undefined") || t.starts_with("?") {
                    Nullability::Optional
                } else {
                    Nullability::Required
                }
            }
            "python" => {
                let t = ty.trim();
                // Optional[X] or X | None is optional
                if t.starts_with("Optional[") || t.contains("| None") {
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
    let mut out = String::with_capacity(name.len());
    let mut prev_was_lower = false;
    for c in name.chars() {
        if c == '_' || c == '-' {
            // separators become underscore
            if !out.ends_with('_') {
                out.push('_');
            }
            prev_was_lower = false;
        } else if c.is_uppercase() {
            if prev_was_lower && !out.is_empty() {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
            prev_was_lower = false;
        } else {
            out.push(c);
            prev_was_lower = c.is_ascii_lowercase();
        }
    }
    out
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
        assert_eq!(canonical_name("APIKey"), "apikey"); // consecutive uppercase treated as acronym
    }

    #[test]
    fn test_canonical_name_mixed() {
        assert_eq!(canonical_name("getUserById"), "get_user_by_id");
        assert_eq!(canonical_name("Total_Amount"), "total_amount");
        assert_eq!(canonical_name("user-id"), "user_id");
    }
}
