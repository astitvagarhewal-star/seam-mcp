//! SQLite-backed incremental graph cache.
//!
//! Layout: `<root>/.seam/seam.db`. Files are keyed by blake3 hash so unchanged
//! files are skipped in microseconds; re-indexing a file deletes and reinserts
//! only its own nodes.

use crate::extract;
use crate::ir::{ContractNode, NodeKind};
use crate::index::lang_for;
use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS files (
    path TEXT PRIMARY KEY,
    hash TEXT NOT NULL,
    lang TEXT NOT NULL,
    mtime INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS nodes (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    lang TEXT NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL,
    name TEXT NOT NULL,
    shape TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_nodes_kind ON nodes(kind);
CREATE INDEX IF NOT EXISTS idx_nodes_name ON nodes(name);
CREATE INDEX IF NOT EXISTS idx_nodes_file ON nodes(file);
"#;

pub struct Store {
    pub root: PathBuf,
    conn: Connection,
}

impl Store {
    pub fn open(root: &Path) -> Result<Store> {
        let dir = root.join(".seam");
        std::fs::create_dir_all(&dir)?;
        let conn = Connection::open(dir.join("seam.db")).context("open seam.db")?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        Ok(Store { root: root.to_path_buf(), conn })
    }

    /// Index one repo-relative file. Returns Ok(true) if the file changed.
    pub fn index_file(&mut self, rel: &str) -> Result<bool> {
        let abs = self.root.join(rel);
        let raw = match std::fs::read(&abs) {
            Ok(t) => t,
            Err(_) => {
                self.remove_file(rel)?;
                return Ok(true);
            }
        };
        let hash = blake3::hash(&raw).to_hex().to_string();
        let text = String::from_utf8_lossy(&raw).into_owned();
        let lang = lang_for(Path::new(rel)).map(|l| l.as_str().to_string()).unwrap_or_default();
        let mtime = std::fs::metadata(&abs)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let prev: Option<String> = self
            .conn
            .query_row("SELECT hash FROM files WHERE path = ?1", params![rel], |r| r.get(0))
            .ok();
        if prev.as_deref() == Some(hash.as_str()) {
            return Ok(false);
        }

        let nodes = extract::extract_file(rel, &text);
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM nodes WHERE file = ?1", params![rel])?;
        for n in &nodes {
            tx.execute(
                "INSERT OR REPLACE INTO nodes (id, kind, lang, file, line, name, shape, detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![n.id, n.kind.as_str(), n.lang, n.file, n.line as i64, n.name, n.shape, n.detail],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO files (path, hash, lang, mtime) VALUES (?1, ?2, ?3, ?4)",
            params![rel, hash, lang, mtime],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn remove_file(&mut self, rel: &str) -> Result<()> {
        self.conn.execute("DELETE FROM nodes WHERE file = ?1", params![rel])?;
        self.conn.execute("DELETE FROM files WHERE path = ?1", params![rel])?;
        Ok(())
    }

    /// Walk the whole repo and index every changed file. Returns number changed.
    pub fn index_repo(&mut self) -> Result<usize> {
        let files = crate::index::walk_files(&self.root);
        let mut changed = 0;
        for f in files {
            let rel = f
                .strip_prefix(&self.root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if rel.is_empty() {
                continue;
            }
            if self.index_file(&rel)? {
                changed += 1;
            }
        }
        Ok(changed)
    }

    pub fn all_nodes(&self) -> Result<Vec<ContractNode>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, lang, file, line, name, shape, detail FROM nodes ORDER BY file, line",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ContractNode {
                id: r.get(0)?,
                kind: NodeKind::parse(&r.get::<_, String>(1)?).unwrap_or(NodeKind::Route),
                lang: r.get(2)?,
                file: r.get(3)?,
                line: r.get::<_, i64>(4)? as u32,
                name: r.get(5)?,
                shape: r.get(6)?,
                detail: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }
}
