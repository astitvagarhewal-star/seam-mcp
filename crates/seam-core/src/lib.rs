//! seam-core: normalized contract IR, tree-sitter extractors, SQLite graph
//! cache, and the cross-boundary seam diff engine.

pub mod db;
pub mod diff;
pub mod error;
pub mod extract;
pub mod index;
pub mod ir;
pub mod lazy_re;

pub use error::{Result, SeamError};
