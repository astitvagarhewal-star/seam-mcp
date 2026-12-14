//! Repo walking (gitignore-aware) and language detection.

use std::path::{Path, PathBuf};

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
        }
    }
}

pub fn lang_for(path: &Path) -> Option<Lang> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        return Some(Lang::Env);
    }
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() {
        Some("rs") => Some(Lang::Rust),
        Some("ts") | Some("tsx") | Some("mts") | Some("cts") => Some(Lang::Ts),
        Some("js") | Some("jsx") | Some("mjs") | Some("cjs") => Some(Lang::Js),
        Some("sql") => Some(Lang::Sql),
        Some("yml") | Some("yaml") => Some(Lang::Yaml),
        Some("py") => Some(Lang::Python),
        Some("go") => Some(Lang::Go),
        Some("prisma") => Some(Lang::Prisma),
        _ => None,
    }
}

/// Walk the repo respecting .gitignore/.git/info/exclude; skip heavy/irrelevant dirs.
pub fn walk_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in ignore::WalkBuilder::new(root)
        .hidden(false) // we filter dirs manually so `.env.example` and friends are indexed
        .git_ignore(true)
        .git_exclude(true)
        .git_global(true)
        .build()
    {
        let Ok(e) = entry else { continue };
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let p = e.path();
        let skip = p.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some("target") | Some("node_modules") | Some(".seam") | Some(".git") | Some("dist") | Some("build")
            )
        });
        if !skip {
            out.push(p.to_path_buf());
        }
    }
    out.sort();
    out
}
