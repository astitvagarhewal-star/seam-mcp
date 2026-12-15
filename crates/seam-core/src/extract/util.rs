//! Shared helpers for the AST-based extractors (ts, rust, python, go).
//! Keeping one copy here deduplicates the tree-sitter traversal boilerplate.

use tree_sitter::{Node, Query, QueryCursor};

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
    let Ok(q) = Query::new(language, src) else {
        tracing::warn!(query = src, "invalid tree-sitter query; skipping");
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
