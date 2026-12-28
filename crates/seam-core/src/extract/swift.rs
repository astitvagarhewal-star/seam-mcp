//! Swift/Apple model extractor: `struct` / `class` / `actor` stored properties.
//!
//! Regex + light region scanning (no tree-sitter grammar / C dependency):
//! `let`/`var` properties inside `Codable` / `Decodable` / `Encodable` models
//! become `JsonField` producer nodes (`Model.field`, detail = the raw Swift
//! type, including the optional `?` marker). Heuristic for DTO/model files:
//! method locals and closure/function types are not modeled, and custom
//! `CodingKeys` wire renames are not honored (the property name is used).
//! SwiftUI/Combine property wrappers (`@Published`, `@State`, ...) still wrap a
//! stored `let`/`var` and are extracted by the same property match.

use crate::extract::util::{line_of, IgnoreLines};
use crate::extract::ContractExtractor;
use crate::index::Lang;
use crate::ir::{ContractNode, NodeKind};
use crate::lazy_re::{group, group_end, group_start, LazyRe};

static RE_CLASS: LazyRe = LazyRe::new(r"(?m)\b(?:struct|class|actor)\s+([A-Za-z_][A-Za-z0-9_]*)");
static RE_PROP: LazyRe = LazyRe::new(r"(?m)\b(?:let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\s*:");

pub struct SwiftExtractor;

impl ContractExtractor for SwiftExtractor {
    fn lang(&self) -> Lang {
        Lang::Swift
    }

    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>) {
        extract(file, text, out)
    }
}

pub fn extract(file: &str, text: &str, out: &mut Vec<ContractNode>) {
    let ignores = IgnoreLines::parse(text);
    let class_caps = RE_CLASS.captures_iter(text);

    for (ci, cap) in class_caps.iter().enumerate() {
        let model = group(cap, 1);
        if model.is_empty() {
            continue;
        }
        let decl_start = group_start(cap, 0);
        let region_end = class_caps
            .get(ci + 1)
            .map(|n| group_start(n, 0))
            .unwrap_or(text.len())
            .max(decl_start)
            .min(text.len());

        let region = &text[decl_start..region_end];
        for pcap in RE_PROP.captures_iter(region) {
            let rel_start = group_start(&pcap, 0);
            let abs_start = decl_start + rel_start;
            let line = line_of(text, abs_start);
            if ignores.is_ignored(line) {
                continue;
            }

            // Skip matches that live entirely on a comment line (`//`, `/*`, ` *`).
            let line_start = text[..abs_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let line_text = text[line_start..].lines().next().unwrap_or("").trim();
            if line_text.starts_with("//")
                || line_text.starts_with("/*")
                || line_text.starts_with('*')
            {
                continue;
            }

            let prop = group(&pcap, 1);
            if prop.is_empty() {
                continue;
            }

            let colon_end = decl_start + group_end(&pcap, 0);
            let ty = scan_type(text, colon_end, region_end);

            out.push(ContractNode::new(
                NodeKind::JsonField,
                "swift",
                file,
                line,
                format!("{model}.{prop}"),
                model.to_string(),
                ty,
            ));
        }
    }
}

/// Read a property type starting just after its colon, stopping at a top-level
/// body delimiter while balancing generic/collection `<...>` / `(...)` /
/// `[...]` commas so `[String: Int]` and `Dictionary<String, Int>` are not
/// truncated at the inner comma/colon. Byte/depth arithmetic is guarded so
/// truncated or malformed input can never panic; the returned slice ends on an
/// ASCII delimiter boundary.
fn scan_type(text: &str, start: usize, max_end: usize) -> String {
    let bytes = text.as_bytes();
    let len = text.len().min(max_end);
    let mut i = start.min(len);
    while i < len && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    let type_start = i;
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;

    while i < len {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'<' | b'(' | b'[' => depth += 1,
            b'>' | b')' | b']' => {
                if depth > 0 {
                    depth -= 1;
                }
                if b == b')' && depth == 0 {
                    let raw = text[type_start..i].trim();
                    return clean_type(raw);
                }
            }
            b',' | b'=' | b'{' | b';' | b'\n' if depth == 0 => {
                let raw = text[type_start..i].trim();
                return clean_type(raw);
            }
            _ => {}
        }
        i += 1;
    }

    let raw = text[type_start..len].trim();
    clean_type(raw)
}

/// Drop a trailing line comment and surrounding whitespace from a captured type.
fn clean_type(raw: &str) -> String {
    raw.split("//").next().unwrap_or(raw).trim().to_string()
}
