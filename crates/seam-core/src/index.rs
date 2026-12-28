//! Repo walking (gitignore-aware), language detection, and workspace path
//! sandboxing.

use crate::error::{Result, SeamError};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Rust,
    Ts,
    Js,
    Sql,
    Env,
    Yaml,
    Python,
    Go,
    Prisma,
    Kotlin,
    Swift,
}

impl Lang {
    pub fn as_str(&self) -> &'static str {
        match self {
            Lang::Rust => "rust",
            Lang::Ts => "ts",
            Lang::Js => "js",
            Lang::Sql => "sql",
            Lang::Env => "env",
            Lang::Yaml => "yaml",
            Lang::Python => "python",
            Lang::Go => "go",
            Lang::Prisma => "prisma",
            Lang::Kotlin => "kotlin",
            Lang::Swift => "swift",
        }
    }
}

pub fn lang_for(path: &Path) -> Option<Lang> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        return Some(Lang::Env);
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .as_deref()
    {
        Some("rs") => Some(Lang::Rust),
        Some("ts") | Some("tsx") | Some("mts") | Some("cts") => Some(Lang::Ts),
        Some("js") | Some("jsx") | Some("mjs") | Some("cjs") => Some(Lang::Js),
        Some("sql") => Some(Lang::Sql),
        Some("yml") | Some("yaml") => Some(Lang::Yaml),
        Some("py") => Some(Lang::Python),
        Some("go") => Some(Lang::Go),
        Some("prisma") => Some(Lang::Prisma),
        // `.kts` Gradle/Kotlin build scripts are intentionally not indexed.
        Some("kt") => Some(Lang::Kotlin),
        Some("swift") => Some(Lang::Swift),
        _ => None,
    }
}

/// Directories never walked or indexed, regardless of .gitignore.
const SKIP_DIRS: [&str; 14] = [
    "target",
    "node_modules",
    ".seam",
    ".git",
    ".venv",
    "venv",
    "dist",
    "build",
    "coverage",
    "__pycache__",
    ".next",
    ".nuxt",
    ".turbo",
    ".cache",
];

/// Repo-relative paths that are generated/vendored and should never enter the
/// contract graph: heavy build/vendor directories and dependency lockfiles.
/// Used by both the repo walker and the `hook-post-edit` fast path.
pub fn is_ignored_path(rel: &str) -> bool {
    let normalized = rel.replace('\\', "/");
    for part in normalized.split('/') {
        if SKIP_DIRS.contains(&part) {
            return true;
        }
    }
    let file = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    let lower = file.to_ascii_lowercase();
    lower.ends_with(".lock")
        || lower.ends_with("-lock.json")
        || lower.ends_with("-lock.yaml")
        || lower.ends_with("-lock.yml")
        || lower.ends_with(".min.js")
        || lower.ends_with(".min.mjs")
        || lower.ends_with(".min.cjs")
}

/// Walk the repo respecting .gitignore/.git/info/exclude; skip heavy/irrelevant
/// dirs and never follow symlinks (symlink loops are impossible with
/// `follow_links(false)`, the `ignore` crate default, set explicitly here).
pub fn walk_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in ignore::WalkBuilder::new(root)
        .hidden(false) // we filter dirs manually so `.env.example` and friends are indexed
        .git_ignore(true)
        .git_exclude(true)
        .git_global(true)
        .follow_links(false) // no symlink loops
        .build()
    {
        let Ok(e) = entry else { continue };
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let p = e.path();
        let skip = p
            .components()
            .any(|c| matches!(c.as_os_str().to_str(), Some(name) if SKIP_DIRS.contains(&name)));
        let rel = rel_path(root, p);
        if !skip && !is_ignored_path(&rel) {
            out.push(p.to_path_buf());
        }
    }
    out.sort();
    out
}

/// Canonicalize `root` once (used as the sandbox anchor).
pub fn canonical_root(root: &Path) -> PathBuf {
    std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

/// Resolve a repo-relative (or absolute) path against the workspace `root`,
/// rejecting anything that escapes the root after canonicalization.
///
/// SECURITY: every path that enters the indexer from an MCP tool call or a
/// hook payload goes through here. Canonicalization collapses `..`, `.` and
/// symlinks, so `root/../../etc/passwd` or a symlink inside the repo pointing
/// outside both resolve outside `root` and are rejected with
/// [`SeamError::PathEscape`].
pub fn resolve_in_root(root: &Path, input: &str) -> Result<PathBuf> {
    let root = canonical_root(root);
    let candidate = Path::new(input);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };

    // Canonicalize when the path exists (resolves symlinks); otherwise reject
    // any lexical escape (`..` components) so non-existent paths can't sneak out.
    let resolved = match std::fs::canonicalize(&joined) {
        Ok(p) => p,
        Err(_) => {
            // Lexically normalize the full absolute candidate; starting from an
            // empty path (not `root`) avoids duplicating root's own components.
            let mut norm = PathBuf::new();
            for comp in joined.components() {
                match comp {
                    Component::Prefix(p) => norm.push(p.as_os_str()),
                    Component::RootDir => norm.push(std::path::MAIN_SEPARATOR_STR),
                    Component::CurDir => {}
                    Component::ParentDir => {
                        norm.pop();
                    }
                    Component::Normal(c) => norm.push(c),
                }
            }
            if norm.starts_with(&root) {
                norm
            } else {
                return Err(SeamError::PathEscape {
                    path: input.to_string(),
                    root: root.display().to_string(),
                });
            }
        }
    };
    if resolved.starts_with(&root) {
        Ok(resolved)
    } else {
        Err(SeamError::PathEscape {
            path: input.to_string(),
            root: root.display().to_string(),
        })
    }
}

/// Repo-relative forward-slash path of `abs` under `root`.
pub fn rel_path(root: &Path, abs: &Path) -> String {
    abs.strip_prefix(root)
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| abs.to_string_lossy().replace('\\', "/"))
}
