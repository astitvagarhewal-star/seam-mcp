//! Protobuf schema extractor (proto2 & proto3).
//!
//! Parses `.proto` files without an external dependency and emits every
//! `message`, nested `message`, `enum`, and field as JSON-contract nodes:
//!
//! - `message` / nested `message` → `Outer.Inner` schema nodes
//! - fields → `Message.field`, with the containing message as shape
//! - `repeated` fields → `unknown[]` (or `Type[]` for message/enum types)
//! - `map<K, V>` fields → `object`
//! - `optional` fields and `oneof` members → ` | null` optionality suffix
//! - `enum` values → both a joined member list and per-value nodes
//!
//! Scalar and well-known types are normalized to the canonical IR spellings
//! used by the other extractors:
//!
//! | Protobuf | IR detail |
//! | :--- | :--- |
//! | `string`, `bytes`, `google.protobuf.Timestamp` | `string` |
//! | `int32`/`int64`/`uint32`/`uint64`/`sint*`/`fixed*`/`float`/`double` | `number` |
//! | `bool` | `boolean` |
//! | `google.protobuf.Struct`, `google.protobuf.Any`, `map<K, V>` | `object` |
//! | `repeated T` | `T[]` (`unknown[]` for scalars) |
//! | message / enum references | reference name preserved |
//!
//! `service`, `rpc`, `option`, `reserved`, and `extensions` blocks are skipped.
//! Comments (`//`, `/* ... */`) never become contracts, and `seam-ignore`
//! directives suppress the anchored declaration.

use crate::extract::util::{line_of, IgnoreLines};
use crate::ir::{ContractNode, NodeKind};

/// Files handled by this extractor.
pub fn handles(file: &str) -> bool {
    file.to_ascii_lowercase().ends_with(".proto")
}

/// Normalize a protobuf scalar or well-known type to the canonical IR spelling.
/// Custom message/enum names are preserved for cross-schema tracing.
pub fn canonical_type(raw: &str) -> String {
    let t = raw.trim().trim_start_matches('.');
    match t {
        "string" | "bytes" => "string".to_string(),
        "bool" => "boolean".to_string(),
        "double" | "float" | "int32" | "int64" | "uint32" | "uint64" | "sint32" | "sint64"
        | "fixed32" | "fixed64" | "sfixed32" | "sfixed64" => "number".to_string(),
        "google.protobuf.Timestamp"
        | "google.protobuf.Duration"
        | "google.protobuf.FieldMask"
        | "google.protobuf.StringValue"
        | "google.protobuf.BytesValue" => "string".to_string(),
        "google.protobuf.Int32Value"
        | "google.protobuf.Int64Value"
        | "google.protobuf.UInt32Value"
        | "google.protobuf.UInt64Value"
        | "google.protobuf.FloatValue"
        | "google.protobuf.DoubleValue" => "number".to_string(),
        "google.protobuf.BoolValue" => "boolean".to_string(),
        "google.protobuf.ListValue" => "unknown[]".to_string(),
        "google.protobuf.Struct" | "google.protobuf.Any" | "google.protobuf.Value" => {
            "object".to_string()
        }
        _ => t.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Str,
    Number,
    Punct(char),
    Other,
}

struct Token {
    tok: Tok,
    start: usize,
}

struct Ctx<'a> {
    file: &'a str,
    text: &'a str,
    ignores: IgnoreLines,
}

/// Extract every message, enum, and field definition in `text`.
pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let ctx = Ctx {
        file,
        text,
        ignores: IgnoreLines::parse(text),
    };
    let tokens = tokenize(text);
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].tok {
            Tok::Ident(ref kw) if kw == "message" => {
                i = parse_message(&ctx, &tokens, i, "", out, 0);
            }
            Tok::Ident(ref kw) if kw == "enum" => {
                i = parse_enum(&ctx, &tokens, i, "", out);
            }
            Tok::Ident(ref kw) if kw == "service" || kw == "extend" => {
                i = skip_block(&tokens, i + 1).max(i + 1);
            }
            _ => i += 1,
        }
    }
}

fn tokenize(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && matches!(bytes.get(i + 1), Some(b'/')) {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && matches!(bytes.get(i + 1), Some(b'*')) {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b == b'"' || b == b'\'' {
            let quote = b;
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    // Escapes can cover a multi-byte UTF-8 character; advance
                    // to the next char boundary so a later slice can never
                    // land inside a code point (or panic).
                    i += 1;
                    if i < bytes.len() {
                        let len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
                        i += len;
                    }
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(Token {
                tok: Tok::Str,
                start,
            });
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(Token {
                tok: Tok::Ident(text[start..i].to_string()),
                start,
            });
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            out.push(Token {
                tok: Tok::Number,
                start,
            });
            continue;
        }
        if b.is_ascii() {
            out.push(Token {
                tok: Tok::Punct(b as char),
                start: i,
            });
            i += 1;
        } else {
            let len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
            out.push(Token {
                tok: Tok::Other,
                start: i,
            });
            i += len;
        }
    }
    out
}

fn ident(token: &Token) -> Option<&str> {
    match &token.tok {
        Tok::Ident(s) => Some(s),
        _ => None,
    }
}

fn is_punct(token: &Token, c: char) -> bool {
    matches!(token.tok, Tok::Punct(p) if p == c)
}

/// Skip a balanced `{...}` group starting at `j`, returning the index after it.
fn skip_block(tokens: &[Token], mut j: usize) -> usize {
    while j < tokens.len() && !is_punct(&tokens[j], '{') {
        if is_punct(&tokens[j], ';') {
            return j + 1;
        }
        j += 1;
    }
    let mut depth = 0i32;
    while j < tokens.len() {
        if is_punct(&tokens[j], '{') {
            depth += 1;
        } else if is_punct(&tokens[j], '}') {
            depth -= 1;
            if depth <= 0 {
                return j + 1;
            }
        }
        j += 1;
    }
    j
}

/// Skip to just after the next top-level `;`, ignoring separators nested in
/// brackets/braces (used for `option`, `reserved`, `extensions`).
fn skip_statement(tokens: &[Token], mut j: usize) -> usize {
    let mut depth = 0i32;
    while j < tokens.len() {
        match tokens[j].tok {
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')' | ']' | '}') => {
                depth -= 1;
                if depth < 0 {
                    return j;
                }
            }
            Tok::Punct(';') if depth == 0 => return j + 1,
            _ => {}
        }
        j += 1;
    }
    j
}

/// Read a possibly package-qualified type name (`Foo`, `pkg.Foo`, `.pkg.Foo`).
fn parse_type_ref(tokens: &[Token], mut j: usize) -> Option<(String, usize)> {
    let mut raw = String::new();
    if tokens.get(j).is_some_and(|t| is_punct(t, '.')) {
        raw.push('.');
        j += 1;
    }
    let mut first = true;
    loop {
        let token = tokens.get(j)?;
        let name = ident(token)?;
        if !first {
            raw.push('.');
        }
        raw.push_str(name);
        first = false;
        j += 1;
        if tokens.get(j).is_some_and(|t| is_punct(t, '.')) {
            j += 1;
            continue;
        }
        break;
    }
    Some((raw, j))
}

fn qualified_name(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}.{name}")
    }
}

fn parse_message(
    ctx: &Ctx<'_>,
    tokens: &[Token],
    def: usize,
    parent: &str,
    out: &mut Vec<ContractNode>,
    depth: usize,
) -> usize {
    let Some(name) = tokens.get(def + 1).and_then(ident).map(str::to_string) else {
        return def + 1;
    };
    let decl_line = line_of(ctx.text, tokens[def + 1].start);
    let full = qualified_name(parent, &name);
    let Some(open) = find_token(tokens, def + 2, '{') else {
        return def + 2;
    };
    // Bound recursion so adversarially deep nesting cannot overflow the stack.
    if depth > 64 {
        return skip_balanced(tokens, open, '{', '}');
    }
    if !ctx.ignores.is_ignored(decl_line) {
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "proto",
            ctx.file,
            decl_line,
            full.clone(),
            "message".to_string(),
            String::new(),
        ));
    }
    parse_message_body(ctx, tokens, open + 1, &full, out, depth)
}

fn find_token(tokens: &[Token], mut j: usize, needle: char) -> Option<usize> {
    while j < tokens.len() {
        if is_punct(&tokens[j], needle) {
            return Some(j);
        }
        if is_punct(&tokens[j], ';') {
            return None;
        }
        j += 1;
    }
    None
}

fn parse_message_body(
    ctx: &Ctx<'_>,
    tokens: &[Token],
    mut j: usize,
    scope: &str,
    out: &mut Vec<ContractNode>,
    depth: usize,
) -> usize {
    let mut brace_depth = 1i32;
    while j < tokens.len() && brace_depth > 0 {
        if is_punct(&tokens[j], '{') {
            brace_depth += 1;
            j += 1;
            continue;
        }
        if is_punct(&tokens[j], '}') {
            brace_depth -= 1;
            j += 1;
            continue;
        }
        if brace_depth != 1 {
            j += 1;
            continue;
        }
        let Some(kw) = ident(&tokens[j]).map(str::to_string) else {
            j += 1;
            continue;
        };
        match kw.as_str() {
            "message" => {
                j = parse_message(ctx, tokens, j, scope, out, depth + 1);
            }
            "enum" => {
                j = parse_enum(ctx, tokens, j, scope, out);
            }
            "oneof" => {
                j = parse_oneof(ctx, tokens, j, scope, out);
            }
            "option" | "reserved" | "extensions" => {
                j = skip_statement(tokens, j + 1);
            }
            "required" | "optional" | "repeated" => {
                if tokens.get(j + 1).and_then(ident) == Some("group") {
                    // Proto2 groups are legacy nested records; skip the whole
                    // grouped body instead of mistaking its brace for a field.
                    j = skip_block(tokens, j + 1).max(j + 1);
                } else {
                    j = parse_field(ctx, tokens, j, Some(kw.as_str()), scope, out);
                }
            }
            "map" if tokens.get(j + 1).is_some_and(|t| is_punct(t, '<')) => {
                j = parse_map_field(ctx, tokens, j, scope, out);
            }
            "group" => {
                j = skip_statement(tokens, j + 1);
            }
            _ => {
                let ty = canonical_type(&kw);
                if ty.is_empty() {
                    j += 1;
                } else {
                    j = parse_field(ctx, tokens, j, None, scope, out);
                }
            }
        }
    }
    j
}

fn parse_field(
    ctx: &Ctx<'_>,
    tokens: &[Token],
    start: usize,
    label: Option<&str>,
    scope: &str,
    out: &mut Vec<ContractNode>,
) -> usize {
    let mut j = start;
    if label.is_some() {
        j += 1;
    }
    let Some((raw_type, after_type)) = parse_type_ref(tokens, j) else {
        return j;
    };
    let Some(field_name) = tokens.get(after_type).and_then(ident).map(str::to_string) else {
        return after_type;
    };
    let line = line_of(ctx.text, tokens[start].start);
    let mut end = after_type + 1;
    // Skip `= <number>` and field options `[...]`.
    while end < tokens.len() && !is_punct(&tokens[end], ';') {
        if is_punct(&tokens[end], '[') {
            end = skip_balanced(tokens, end, '[', ']');
            continue;
        }
        end += 1;
    }
    if end < tokens.len() {
        end += 1;
    }
    let optional = matches!(label, Some("optional"));
    if ctx.ignores.is_ignored(line) {
        return end;
    }
    let mut detail = canonical_type(&raw_type);
    if label == Some("repeated") {
        detail = repeated_detail(&detail);
    } else if optional {
        detail.push_str(" | null");
    }
    out.push(ContractNode::new(
        NodeKind::JsonField,
        "proto",
        ctx.file,
        line,
        format!("{scope}.{field_name}"),
        scope.to_string(),
        detail,
    ));
    end
}

fn repeated_detail(inner: &str) -> String {
    match inner {
        "string" | "number" | "boolean" | "object" | "null" => "unknown[]".to_string(),
        _ if inner.ends_with("[]") => inner.to_string(),
        _ => format!("{inner}[]"),
    }
}

fn parse_map_field(
    ctx: &Ctx<'_>,
    tokens: &[Token],
    start: usize,
    scope: &str,
    out: &mut Vec<ContractNode>,
) -> usize {
    let Some(key_open) = find_token(tokens, start + 1, '<') else {
        return start + 1;
    };
    let Some((_key, mut j)) = parse_type_ref(tokens, key_open + 1) else {
        return start + 1;
    };
    if j < tokens.len() && is_punct(&tokens[j], ',') {
        j += 1;
    } else {
        return j;
    }
    let Some((_value, mut j)) = parse_type_ref(tokens, j) else {
        return j;
    };
    if j < tokens.len() && is_punct(&tokens[j], '>') {
        j += 1;
    } else {
        return j;
    }
    let Some(field_name) = tokens.get(j).and_then(ident).map(str::to_string) else {
        return j;
    };
    j += 1;
    while j < tokens.len() && !is_punct(&tokens[j], ';') {
        if is_punct(&tokens[j], '[') {
            j = skip_balanced(tokens, j, '[', ']');
            continue;
        }
        j += 1;
    }
    if j < tokens.len() {
        j += 1;
    }
    let line = line_of(ctx.text, tokens[start].start);
    if !ctx.ignores.is_ignored(line) {
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "proto",
            ctx.file,
            line,
            format!("{scope}.{field_name}"),
            scope.to_string(),
            "object".to_string(),
        ));
    }
    j
}

fn parse_oneof(
    ctx: &Ctx<'_>,
    tokens: &[Token],
    def: usize,
    scope: &str,
    out: &mut Vec<ContractNode>,
) -> usize {
    let Some(name) = tokens.get(def + 1).and_then(ident).map(str::to_string) else {
        return def + 1;
    };
    let Some(open) = find_token(tokens, def + 2, '{') else {
        return def + 2;
    };
    let group_line = line_of(ctx.text, tokens[def + 1].start);
    let group_ignored = ctx.ignores.is_ignored(group_line);
    let mut j = open + 1;
    let mut members: Vec<String> = Vec::new();
    while j < tokens.len() && !is_punct(&tokens[j], '}') {
        let Some(kw) = ident(&tokens[j]).map(str::to_string) else {
            j += 1;
            continue;
        };
        if kw == "option" || kw == "reserved" {
            j = skip_statement(tokens, j + 1);
            continue;
        }
        let field_start = j;
        let Some((raw_type, after_type)) = parse_type_ref(tokens, j) else {
            j += 1;
            continue;
        };
        let Some(field_name) = tokens.get(after_type).and_then(ident).map(str::to_string) else {
            j = after_type + 1;
            continue;
        };
        let line = line_of(ctx.text, tokens[field_start].start);
        j = after_type + 1;
        while j < tokens.len() && !is_punct(&tokens[j], ';') {
            if is_punct(&tokens[j], '[') {
                j = skip_balanced(tokens, j, '[', ']');
                continue;
            }
            j += 1;
        }
        if j < tokens.len() {
            j += 1;
        }
        members.push(field_name.clone());
        if !ctx.ignores.is_ignored(line) {
            let mut detail = canonical_type(&raw_type);
            detail.push_str(" | null");
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "proto",
                ctx.file,
                line,
                format!("{scope}.{field_name}"),
                scope.to_string(),
                detail,
            ));
        }
    }
    if j < tokens.len() {
        j += 1;
    }
    if !group_ignored && !members.is_empty() {
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "proto",
            ctx.file,
            group_line,
            format!("{scope}.{name}"),
            "oneof".to_string(),
            members.join("|"),
        ));
    }
    j
}

fn parse_enum(
    ctx: &Ctx<'_>,
    tokens: &[Token],
    def: usize,
    parent: &str,
    out: &mut Vec<ContractNode>,
) -> usize {
    let Some(name) = tokens.get(def + 1).and_then(ident).map(str::to_string) else {
        return def + 1;
    };
    let Some(open) = find_token(tokens, def + 2, '{') else {
        return def + 2;
    };
    let full = qualified_name(parent, &name);
    let decl_line = line_of(ctx.text, tokens[def + 1].start);
    let decl_ignored = ctx.ignores.is_ignored(decl_line);
    let mut j = open + 1;
    let mut values: Vec<(String, u32)> = Vec::new();
    while j < tokens.len() && !is_punct(&tokens[j], '}') {
        let Some(value) = ident(&tokens[j]).map(str::to_string) else {
            j += 1;
            continue;
        };
        if value == "option" || value == "reserved" {
            j = skip_statement(tokens, j + 1);
            continue;
        }
        let value_line = line_of(ctx.text, tokens[j].start);
        values.push((value, value_line));
        j += 1;
        while j < tokens.len() && !is_punct(&tokens[j], ';') && !is_punct(&tokens[j], '}') {
            if is_punct(&tokens[j], '[') {
                j = skip_balanced(tokens, j, '[', ']');
                continue;
            }
            j += 1;
        }
        if j < tokens.len() && is_punct(&tokens[j], ';') {
            j += 1;
        }
    }
    if j < tokens.len() {
        j += 1;
    }
    if !decl_ignored {
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "proto",
            ctx.file,
            decl_line,
            full.clone(),
            "enum".to_string(),
            values
                .iter()
                .map(|(value, _)| value.as_str())
                .collect::<Vec<_>>()
                .join("|"),
        ));
        for (value, line) in values {
            if ctx.ignores.is_ignored(line) {
                continue;
            }
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "proto",
                ctx.file,
                line,
                format!("{full}.{value}"),
                full.clone(),
                "enum_value".to_string(),
            ));
        }
    }
    j
}

fn skip_balanced(tokens: &[Token], mut j: usize, open: char, close: char) -> usize {
    let mut depth = 0i32;
    while j < tokens.len() {
        if is_punct(&tokens[j], open) {
            depth += 1;
        } else if is_punct(&tokens[j], close) {
            depth -= 1;
            if depth <= 0 {
                return j + 1;
            }
        }
        j += 1;
    }
    j
}

#[cfg(test)]
mod tests {
    use super::canonical_type;

    #[test]
    fn scalar_and_well_known_types_are_canonical() {
        assert_eq!(canonical_type("string"), "string");
        assert_eq!(canonical_type("bytes"), "string");
        assert_eq!(canonical_type("bool"), "boolean");
        assert_eq!(canonical_type("sint64"), "number");
        assert_eq!(canonical_type("double"), "number");
        assert_eq!(canonical_type("google.protobuf.Timestamp"), "string");
        assert_eq!(canonical_type("google.protobuf.Struct"), "object");
        assert_eq!(canonical_type("google.protobuf.Any"), "object");
        assert_eq!(canonical_type("Customer"), "Customer");
        assert_eq!(canonical_type(".pkg.Customer"), "pkg.Customer");
    }
}
