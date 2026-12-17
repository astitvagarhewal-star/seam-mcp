//! Shared helpers for the AST-based extractors (ts, rust, python, go).
//! Keeping one copy here deduplicates the tree-sitter traversal boilerplate.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use tree_sitter::{Node, Query, QueryCursor};

/// Compiled tree-sitter queries are expensive to build (each `Query::new`
/// compiles the S-expression against the grammar) and every extractor runs the
/// same handful of static queries on every file. Cache them per
/// `(Language, query source)` so repo-wide indexing compiles each query once.
fn cached_query(language: &tree_sitter::Language, src: &str) -> Option<Arc<Query>> {
    type Key = (tree_sitter::Language, String);
    type Cache = Mutex<HashMap<Key, Option<Arc<Query>>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (language.clone(), src.to_string());
    if let Ok(map) = cache.lock() {
        if let Some(entry) = map.get(&key) {
            return entry.clone();
        }
    }
    let compiled = Query::new(language, src).ok().map(Arc::new);
    if compiled.is_none() {
        tracing::warn!(query = src, "invalid tree-sitter query; skipping");
    }
    if let Ok(mut map) = cache.lock() {
        // Bound the cache defensively in case a caller ever passes dynamic
        // query strings; the extractors only use static queries.
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(key, compiled.clone());
    }
    compiled
}

/// Run one tree-sitter query over `root`, invoking `f` for every capture.
/// Invalid queries log a warning and yield nothing — never a panic.
pub fn run_query(
    language: &tree_sitter::Language,
    root: Node,
    bytes: &[u8],
    src: &str,
    mut f: impl FnMut(Node),
) {
    use streaming_iterator::StreamingIteratorMut;
    let Some(q) = cached_query(language, src) else {
        return;
    };
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&q, root, bytes);
    while let Some(m) = matches.next_mut() {
        for cap in m.captures() {
            f(cap.node);
        }
    }
}

/// UTF-8 text of a node, empty string on decode failure (never a panic).
pub fn text_of(node: Node, bytes: &[u8]) -> String {
    node.utf8_text(bytes).unwrap_or("").to_string()
}

/// 1-based line number of a byte offset. Clamps to the nearest char boundary
/// so a bad offset can never panic on slicing.
pub fn line_of(text: &str, byte_offset: usize) -> u32 {
    let mut end = byte_offset.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].matches('\n').count() as u32 + 1
}

/// Parse `text` with `language`; `None` (with a warning) if the grammar or
/// parse fails — callers treat that as "no nodes", never as a crash.
pub fn parse(language: &tree_sitter::Language, text: &str) -> Option<tree_sitter::Tree> {
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(language).is_err() {
        tracing::warn!("tree-sitter: failed to set language");
        return None;
    }
    parser.parse(text, None)
}

/// Inline suppression directives (`seam-ignore`) parsed once per file.
///
/// A directive is only recognized inside a comment (`//`, `#`, `--`, or
/// `/*`), never inside a string literal. Two styles are supported:
///
/// ```text
/// password_hash: string; // seam-ignore   <- same-line directive
/// // seam-ignore
/// password_hash: string;                  <- standalone directive line
/// ```
///
/// A standalone comment line suppresses the line it sits on *and* the next
/// line, which lets a directive sit above a Rust attribute or a multi-line
/// field declaration. Everything is line-based, so extractors simply skip the
/// contract node anchored to an ignored line.
#[derive(Debug, Default)]
pub(crate) struct IgnoreLines {
    lines: HashSet<u32>,
}

impl IgnoreLines {
    /// Scan `text` for `seam-ignore` directives (1-based line numbers).
    pub(crate) fn parse(text: &str) -> Self {
        let mut lines = HashSet::new();
        for (idx, line) in text.lines().enumerate() {
            let line_no = idx as u32 + 1;
            let Some(comment_at) = comment_start(line) else {
                continue;
            };
            if !line[comment_at..].contains("seam-ignore") {
                continue;
            }
            lines.insert(line_no);
            if line[..comment_at].trim().is_empty() {
                // Standalone comment: also suppress the declaration below it.
                lines.insert(line_no + 1);
            }
        }
        Self { lines }
    }

    /// Whether the 1-based `line` carries (or follows) a `seam-ignore`.
    pub(crate) fn is_ignored(&self, line: u32) -> bool {
        self.lines.contains(&line)
    }
}

/// Byte offset where a comment starts, skipping markers inside quoted strings
/// and Rust attributes (`#[...]` / `#![...]`). Returns `None` for code lines
/// without comments.
fn comment_start(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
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
            b'"' | b'`' => {
                quote = Some(b);
                i += 1;
            }
            b'\'' => {
                // Distinguish a quoted string/char literal from a Rust lifetime
                // (`<'a>` has no closing quote on the line).
                if line[i + 1..].contains('\'') {
                    quote = Some(b'\'');
                }
                i += 1;
            }
            b'/' if matches!(bytes.get(i + 1), Some(b'/') | Some(b'*')) => return Some(i),
            // `#[...]` / `#![...]` are Rust attributes, not comments.
            b'#' if !matches!(bytes.get(i + 1), Some(b'[') | Some(b'!')) => return Some(i),
            b'-' if bytes.get(i + 1) == Some(&b'-') => return Some(i),
            _ => i += 1,
        }
    }
    None
}
