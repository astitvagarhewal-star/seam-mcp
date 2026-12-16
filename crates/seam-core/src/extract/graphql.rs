//! GraphQL SDL extractor: `type`, `input`, `interface`, `enum`, `scalar`, and
//! `union` definitions become JSON-field producers in the shared IR.
//!
//! GraphQL scalars are normalized to the same canonical spellings the other
//! extractors feed into [`crate::ir::CanonicalType`]:
//!
//! | GraphQL | canonical IR |
//! | :--- | :--- |
//! | `ID`, `String`, `UUID`, `Date`, `DateTime` | `string` |
//! | `Int`, `Float`, `BigInt`, `Long` | `number` |
//! | `Boolean` | `boolean` |
//! | `JSON` | `object` |
//! | `[T]` (any nesting, with/without `!`) | `array` |
//!
//! Non-null markers (`T!`) are stripped because nullability is already encoded
//! by `Option<T>` / `T | null` / `?` in the other languages. Custom types and
//! enum references keep their name so they remain traceable across schemas.
//!
//! The parser is a small tokenizer + recursive walker (no extra dependency);
//! comments, descriptions, field arguments, directives, and default values are
//! skipped without being mistaken for fields.

use crate::extract::util::{line_of, IgnoreLines};
use crate::ir::{ContractNode, NodeKind};

/// Files handled by this extractor: `.graphql` and `.gql`.
pub fn handles(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    lower.ends_with(".graphql") || lower.ends_with(".gql")
}

/// Normalize a GraphQL type reference (`[String!]!`, `ID`, `Customer`) into a
/// canonical IR type string.
pub fn canonical_type(raw: &str) -> String {
    let mut t = raw.trim();
    while let Some(stripped) = t.strip_suffix('!') {
        t = stripped.trim_end();
    }
    if t.starts_with('[') {
        return "unknown[]".to_string();
    }
    match t.to_ascii_lowercase().as_str() {
        "id" | "string" | "uuid" | "date" | "datetime" | "time" | "email" | "url" | "uri" => {
            "string"
        }
        "int" | "float" | "long" | "bigint" | "decimal" | "number" => "number",
        "boolean" | "bool" => "boolean",
        "json" | "jsonobject" => "object",
        _ => t,
    }
    .to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Str,
    Punct(char),
    Other,
}

struct Token {
    tok: Tok,
    start: usize,
    end: usize,
}

struct Ctx<'a> {
    file: &'a str,
    text: &'a str,
    ignores: IgnoreLines,
}

/// Extract every SDL definition in `text` into `out`.
pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let ctx = Ctx {
        file,
        text,
        ignores: IgnoreLines::parse(text),
    };
    let tokens = tokenize(text);
    let mut i = 0;
    while i < tokens.len() {
        let Some(keyword) = ident(&tokens[i]).map(str::to_string) else {
            i += 1;
            continue;
        };
        let def = if keyword == "extend" { i + 1 } else { i };
        let Some(kind) = tokens.get(def).and_then(ident).map(str::to_string) else {
            i += 1;
            continue;
        };
        let next = match kind.as_str() {
            "type" | "input" | "interface" => parse_object(&ctx, &tokens, def, &kind, out),
            "enum" => parse_enum(&ctx, &tokens, def, out),
            "scalar" => parse_scalar(&ctx, &tokens, def, out),
            "union" => parse_union(&ctx, &tokens, def, out),
            _ => def + 1,
        };
        i = next.max(i + 1);
    }
}

fn tokenize(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'"' {
            let start = i;
            if bytes[i..].starts_with(b"\"\"\"") {
                i += 3;
                while i + 2 < bytes.len() && !bytes[i..].starts_with(b"\"\"\"") {
                    i += 1;
                }
                i = (i + 3).min(bytes.len());
            } else {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        // Escapes may cover multi-byte UTF-8 characters;
                        // advance by the escaped character's full width so
                        // subsequent token starts stay on char boundaries.
                        i += 1;
                        if i < bytes.len() {
                            let len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
                            i += len;
                        }
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            out.push(Token {
                tok: Tok::Str,
                start,
                end: i.min(bytes.len()),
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
                end: i,
            });
            continue;
        }
        if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.') {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'-' | b'+' | b'.' | b'e' | b'E'))
            {
                i += 1;
            }
            out.push(Token {
                tok: Tok::Other,
                start,
                end: i,
            });
            continue;
        }
        if b.is_ascii() {
            out.push(Token {
                tok: Tok::Punct(b as char),
                start: i,
                end: i + 1,
            });
            i += 1;
        } else {
            let len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
            out.push(Token {
                tok: Tok::Other,
                start: i,
                end: i + len,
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

/// Skip a balanced `(...)`, `[...]`, or `{...}` group starting at `j`.
fn skip_balanced(tokens: &[Token], mut j: usize) -> usize {
    let mut depth = 0i32;
    while j < tokens.len() {
        if let Tok::Punct(p) = tokens[j].tok {
            if matches!(p, '(' | '[' | '{') {
                depth += 1;
            } else if matches!(p, ')' | ']' | '}') {
                depth -= 1;
                if depth <= 0 {
                    return j + 1;
                }
            }
        }
        j += 1;
    }
    j
}

/// Skip one directive: `@name` plus an optional balanced argument list.
fn skip_directive(tokens: &[Token], mut j: usize) -> usize {
    j += 1; // '@'
    if tokens.get(j).and_then(ident).is_some() {
        j += 1;
    }
    if j < tokens.len() && is_punct(&tokens[j], '(') {
        j = skip_balanced(tokens, j);
    }
    j
}

/// From just after a field type, skip arguments/directives/default values
/// until the next `name:` pair or the closing brace at this depth.
fn skip_to_next_field(tokens: &[Token], mut j: usize) -> usize {
    while j < tokens.len() {
        if is_punct(&tokens[j], '}') {
            return j;
        }
        if is_punct(&tokens[j], '{') || is_punct(&tokens[j], '(') || is_punct(&tokens[j], '[') {
            j = skip_balanced(tokens, j);
            continue;
        }
        if is_punct(&tokens[j], '@') {
            j = skip_directive(tokens, j);
            continue;
        }
        if ident(&tokens[j]).is_some() {
            let mut k = j + 1;
            if k < tokens.len() && is_punct(&tokens[k], '(') {
                k = skip_balanced(tokens, k);
            }
            if k < tokens.len() && is_punct(&tokens[k], ':') {
                return j;
            }
        }
        j += 1;
    }
    j
}

/// Read a type reference (`Name`, `Name!`, `[Type!]!`, nested lists) and
/// return its source text plus the index just past it.
fn parse_type_ref(text: &str, tokens: &[Token], j: usize) -> (String, usize) {
    let Some(first) = tokens.get(j) else {
        return (String::new(), j);
    };
    let start = first.start;
    let mut end = first.end;
    let mut k = j;
    if is_punct(first, '[') {
        let mut depth = 0i32;
        while k < tokens.len() {
            if is_punct(&tokens[k], '[') {
                depth += 1;
            } else if is_punct(&tokens[k], ']') {
                depth -= 1;
                if depth == 0 {
                    end = tokens[k].end;
                    k += 1;
                    break;
                }
            }
            end = tokens[k].end;
            k += 1;
        }
    } else if ident(first).is_some() {
        k += 1;
    } else {
        return (String::new(), j);
    }
    if k < tokens.len() && is_punct(&tokens[k], '!') {
        end = tokens[k].end;
        k += 1;
    }
    let raw = text.get(start..end).unwrap_or("").to_string();
    (raw, k)
}

/// Parse a `type` / `input` / `interface` definition. Returns the index after
/// the closing brace.
fn parse_object(
    ctx: &Ctx<'_>,
    tokens: &[Token],
    def: usize,
    shape: &str,
    out: &mut Vec<ContractNode>,
) -> usize {
    let Some(name) = tokens.get(def + 1).and_then(ident).map(str::to_string) else {
        return def + 1;
    };
    let line = line_of(ctx.text, tokens[def + 1].start);
    let mut j = def + 2;
    while j < tokens.len() && !is_punct(&tokens[j], '{') {
        if is_punct(&tokens[j], '@') {
            j = skip_directive(tokens, j);
        } else {
            j += 1;
        }
    }
    if j >= tokens.len() {
        return j;
    }
    if !ctx.ignores.is_ignored(line) {
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "graphql",
            ctx.file,
            line,
            name.clone(),
            shape.to_string(),
            String::new(),
        ));
    }
    j += 1;
    parse_fields(ctx, tokens, j, &name, out)
}

fn parse_fields(
    ctx: &Ctx<'_>,
    tokens: &[Token],
    mut j: usize,
    type_name: &str,
    out: &mut Vec<ContractNode>,
) -> usize {
    let mut depth = 1i32;
    while j < tokens.len() && depth > 0 {
        if is_punct(&tokens[j], '{') {
            depth += 1;
            j += 1;
            continue;
        }
        if is_punct(&tokens[j], '}') {
            depth -= 1;
            j += 1;
            continue;
        }
        if depth != 1 {
            j += 1;
            continue;
        }
        if is_punct(&tokens[j], '@') {
            j = skip_directive(tokens, j);
            continue;
        }
        if is_punct(&tokens[j], '(') || is_punct(&tokens[j], '[') {
            j = skip_balanced(tokens, j);
            continue;
        }
        if let Some(field) = ident(&tokens[j]).map(str::to_string) {
            let field_line = line_of(ctx.text, tokens[j].start);
            let mut k = j + 1;
            if k < tokens.len() && is_punct(&tokens[k], '(') {
                k = skip_balanced(tokens, k);
            }
            if k < tokens.len() && is_punct(&tokens[k], ':') {
                let (raw, next) = parse_type_ref(ctx.text, tokens, k + 1);
                if !raw.is_empty() && !ctx.ignores.is_ignored(field_line) {
                    out.push(ContractNode::new(
                        NodeKind::JsonField,
                        "graphql",
                        ctx.file,
                        field_line,
                        format!("{type_name}.{field}"),
                        type_name.to_string(),
                        canonical_type(&raw),
                    ));
                }
                j = skip_to_next_field(tokens, next);
                continue;
            }
        }
        j += 1;
    }
    j
}

fn parse_enum(ctx: &Ctx<'_>, tokens: &[Token], def: usize, out: &mut Vec<ContractNode>) -> usize {
    let Some(name) = tokens.get(def + 1).and_then(ident).map(str::to_string) else {
        return def + 1;
    };
    let line = line_of(ctx.text, tokens[def + 1].start);
    let mut j = def + 2;
    while j < tokens.len() && !is_punct(&tokens[j], '{') {
        if is_punct(&tokens[j], '@') {
            j = skip_directive(tokens, j);
        } else {
            j += 1;
        }
    }
    if j >= tokens.len() {
        return j;
    }
    j += 1;
    let mut values: Vec<(String, u32)> = Vec::new();
    while j < tokens.len() && !is_punct(&tokens[j], '}') {
        if is_punct(&tokens[j], '@') {
            j = skip_directive(tokens, j);
            continue;
        }
        if let Some(value) = ident(&tokens[j]).map(str::to_string) {
            values.push((value, line_of(ctx.text, tokens[j].start)));
        }
        j += 1;
    }
    if j < tokens.len() {
        j += 1;
    }
    if !ctx.ignores.is_ignored(line) {
        let detail = values
            .iter()
            .map(|(v, _)| v.as_str())
            .collect::<Vec<_>>()
            .join("|");
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "graphql",
            ctx.file,
            line,
            name.clone(),
            "enum".to_string(),
            detail,
        ));
        for (value, value_line) in values {
            if ctx.ignores.is_ignored(value_line) {
                continue;
            }
            out.push(ContractNode::new(
                NodeKind::JsonField,
                "graphql",
                ctx.file,
                value_line,
                format!("{name}.{value}"),
                name.clone(),
                "enum_value".to_string(),
            ));
        }
    }
    j
}

fn parse_scalar(ctx: &Ctx<'_>, tokens: &[Token], def: usize, out: &mut Vec<ContractNode>) -> usize {
    let Some(name) = tokens.get(def + 1).and_then(ident).map(str::to_string) else {
        return def + 1;
    };
    let line = line_of(ctx.text, tokens[def + 1].start);
    let mut j = def + 2;
    while j < tokens.len() && is_punct(&tokens[j], '@') {
        j = skip_directive(tokens, j);
    }
    if !ctx.ignores.is_ignored(line) {
        let detail = canonical_type(&name);
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "graphql",
            ctx.file,
            line,
            name,
            "scalar".to_string(),
            detail,
        ));
    }
    j
}

fn parse_union(ctx: &Ctx<'_>, tokens: &[Token], def: usize, out: &mut Vec<ContractNode>) -> usize {
    let Some(name) = tokens.get(def + 1).and_then(ident).map(str::to_string) else {
        return def + 1;
    };
    let line = line_of(ctx.text, tokens[def + 1].start);
    let mut j = def + 2;
    while j < tokens.len() && !is_punct(&tokens[j], '=') {
        if is_punct(&tokens[j], '@') {
            j = skip_directive(tokens, j);
        } else {
            j += 1;
        }
    }
    if j < tokens.len() {
        j += 1;
    }
    let mut members: Vec<String> = Vec::new();
    let mut expect_member = true;
    while j < tokens.len() {
        if expect_member {
            if let Some(member) = ident(&tokens[j]).map(str::to_string) {
                members.push(member);
                expect_member = false;
                j += 1;
                continue;
            }
            if is_punct(&tokens[j], '|') {
                j += 1;
                continue;
            }
            break;
        }
        if is_punct(&tokens[j], '|') {
            expect_member = true;
            j += 1;
            continue;
        }
        break;
    }
    if !ctx.ignores.is_ignored(line) {
        out.push(ContractNode::new(
            NodeKind::JsonField,
            "graphql",
            ctx.file,
            line,
            name,
            "union".to_string(),
            members.join("|"),
        ));
    }
    j
}

#[cfg(test)]
mod tests {
    use super::canonical_type;

    #[test]
    fn canonical_scalars_lists_and_non_null() {
        assert_eq!(canonical_type("ID"), "string");
        assert_eq!(canonical_type("String!"), "string");
        assert_eq!(canonical_type("Int"), "number");
        assert_eq!(canonical_type("Float!"), "number");
        assert_eq!(canonical_type("Boolean"), "boolean");
        assert_eq!(canonical_type("[String!]!"), "unknown[]");
        assert_eq!(canonical_type("[[Int]]"), "unknown[]");
        assert_eq!(canonical_type("Customer!"), "Customer");
    }
}
