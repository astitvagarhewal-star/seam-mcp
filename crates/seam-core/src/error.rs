//! Typed error surface for seam-core. Every fallible library path returns
//! [`SeamError`] — no `unwrap`/`expect`/`panic!` on any input-driven path.

use std::path::PathBuf;

/// Errors produced by seam-core. Mapped into structured MCP errors by seam-mcp.
#[derive(Debug, thiserror::Error)]
pub enum SeamError {
    #[error("io error at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("sqlite error: {0}")]
    Sql(#[from] rusqlite::Error),

    #[error("invalid regex pattern: {0}")]
    Regex(#[from] regex::Error),

    #[error("utf8 decode error: {0}")]
    Utf8(#[from] std::str::Utf8Error),

    #[error("path `{path}` escapes workspace root `{root}`")]
    PathEscape { path: String, root: String },

    #[error("path `{0}` is not a file or does not exist")]
    NotAFile(PathBuf),

    #[error("invalid input: {0}")]
    InvalidInput(String),
}

/// Convenient result alias used across seam-core.
pub type Result<T> = std::result::Result<T, SeamError>;

impl SeamError {
    /// Short machine-readable kind, embedded in MCP error payloads.
    pub fn kind(&self) -> &'static str {
        match self {
            SeamError::Io { .. } => "io",
            SeamError::Sql(_) => "sqlite",
            SeamError::Regex(_) => "regex",
            SeamError::Utf8(_) => "utf8",
            SeamError::PathEscape { .. } => "path_escape",
            SeamError::NotAFile(_) => "not_a_file",
            SeamError::InvalidInput(_) => "invalid_input",
        }
    }

    pub(crate) fn io(path: impl Into<String>, source: std::io::Error) -> Self {
        SeamError::Io {
            path: path.into(),
            source,
        }
    }
}
