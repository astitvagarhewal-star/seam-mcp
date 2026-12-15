//! Panic-free lazily-compiled regexes.
//!
//! Static patterns are compiled on first use and cached. A pattern that fails
//! to compile (a programmer error, never input-driven) degrades to "never
//! matches" instead of panicking: every method takes `&self` and returns
//! `Option`/empty iterators, so no library path can `unwrap` a `Regex::new`
//! failure. Failures are logged once via `tracing`.

use regex::{Captures, Regex};
use std::borrow::Cow;
use std::sync::OnceLock;

pub struct LazyRe {
    pattern: &'static str,
    cell: OnceLock<Option<Regex>>,
}

impl LazyRe {
    pub const fn new(pattern: &'static str) -> Self {
        Self {
            pattern,
            cell: OnceLock::new(),
        }
    }

    fn get(&self) -> Option<&Regex> {
        self.cell
            .get_or_init(|| match Regex::new(self.pattern) {
                Ok(re) => Some(re),
                Err(e) => {
                    tracing::warn!(pattern = self.pattern, error = %e, "invalid static regex; treating as never-match");
                    None
                }
            })
            .as_ref()
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.get().is_some_and(|re| re.is_match(text))
    }

    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        self.get().and_then(|re| re.captures(text))
    }

    /// Collecting into a `Vec` keeps lifetimes trivial; call sites only iterate.
    pub fn captures_iter<'t>(&self, text: &'t str) -> Vec<Captures<'t>> {
        match self.get() {
            Some(re) => re.captures_iter(text).collect(),
            None => Vec::new(),
        }
    }

    pub fn replace_all<'t>(&self, text: &'t str, rep: &str) -> Cow<'t, str> {
        match self.get() {
            Some(re) => re.replace_all(text, rep),
            None => Cow::Borrowed(text),
        }
    }
}

/// Capture group `i` as `&str`, empty when the group did not participate.
/// Panic-free replacement for `cap[i]` indexing.
pub fn group<'t>(cap: &Captures<'t>, i: usize) -> &'t str {
    cap.get(i).map(|m| m.as_str()).unwrap_or("")
}

/// Byte offset of capture group `i`, 0 when absent. Panic-free replacement
/// for `cap.get(i).unwrap().start()`.
pub fn group_start(cap: &Captures<'_>, i: usize) -> usize {
    cap.get(i).map(|m| m.start()).unwrap_or(0)
}

/// Byte offset just past capture group `i`, 0 when absent. Panic-free
/// replacement for `cap.get(i).unwrap().end()`.
pub fn group_end(cap: &Captures<'_>, i: usize) -> usize {
    cap.get(i).map(|m| m.end()).unwrap_or(0)
}
