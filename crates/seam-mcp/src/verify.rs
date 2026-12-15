//! `seam-mcp verify` — one-shot CLI check (handy for CI and tests).

use seam_core::db::Store;
use seam_core::diff;
use seam_core::index::canonical_root;
use std::path::PathBuf;

#[derive(clap::Args)]
pub struct VerifyArgs {
    /// Repo root to scan
    #[arg(long, default_value = ".")]
    pub root: PathBuf,
    /// Restrict to these repo-relative paths
    #[arg(long)]
    pub paths: Option<Vec<String>>,
    /// Filter by severity: "error" or "warning"
    #[arg(long)]
    pub severity: Option<String>,
    /// Emit JSON instead of text
    #[arg(long)]
    pub json: bool,
}

pub fn run_verify(args: VerifyArgs) -> anyhow::Result<()> {
    let root = canonical_root(&args.root);
    if let Some(paths) = &args.paths {
        for p in paths {
            if p.split(['/', '\\']).any(|seg| seg == "..") {
                anyhow::bail!("path `{p}` must stay inside the workspace root");
            }
        }
    }
    let mut store = Store::open(&root)?;
    let changed = store.index_repo()?;
    let nodes = store.all_nodes()?;
    let mm = diff::verify(&nodes);
    let mm = diff::path_filter(mm, &args.paths.clone().unwrap_or_default());
    let mm = diff::severity_filter(mm, args.severity.as_deref());

    if args.json {
        println!("{}", serde_json::to_string_pretty(&mm)?);
    } else if mm.is_empty() {
        println!(
            "seam-mcp: all seams intact ({} nodes indexed, {changed} files changed)",
            nodes.len()
        );
    } else {
        println!("seam-mcp: {} mismatch(es)", mm.len());
        for m in &mm {
            println!(
                "[{}] {} {}",
                m.kind.as_str(),
                m.severity.as_str(),
                m.message
            );
            if let Some(p) = &m.producer {
                println!("  producer: {}:{} ({})", p.file, p.line, p.name);
            }
            if let Some(c) = &m.consumer {
                println!("  consumer: {}:{} ({})", c.file, c.line, c.name);
            }
        }
    }
    Ok(())
}
