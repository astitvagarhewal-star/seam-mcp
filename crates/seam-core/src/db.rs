//! SQLite-backed incremental graph cache.
//!
//! Layout: `<root>/.seam/seam.db`. Files are keyed by blake3 hash so unchanged
//! files are skipped in microseconds; re-indexing a file deletes and reinserts
//! only its own nodes.
//!
//! Concurrency: every connection sets `journal_mode=WAL`, `synchronous=NORMAL`
//! and `busy_timeout=5000`, so the persistent stdio MCP server and concurrent
//! `hook-post-edit` processes never fail with `SQLITE_BUSY`. All tree-sitter
//! parsing and rusqlite calls are invoked by seam-mcp inside
//! `tokio::task::spawn_blocking` (bounded by a semaphore), keeping Tokio worker
//! threads and stdio JSON-RPC framing non-blocking.

use crate::error::{Result, SeamError};
use crate::extract;
use crate::index::lang_for;
use crate::ir::{ContractNode, NodeKind};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Files larger than this are never fed to tree-sitter (minified bundles would
/// spike RSS); they are purged from the index and skipped cleanly.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024; // 1 MB

/// Bumped whenever extraction/normalization changes in a way that makes cached
/// rows stale. Stored in SQLite `PRAGMA user_version`; a mismatch purges the
/// cache on open so old indexes never feed stale nodes to consumers.
pub const CACHE_SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS files (
    path TEXT PRIMARY KEY,
    hash TEXT NOT NULL,
    lang TEXT NOT NULL,
    mtime INTEGER NOT NULL,
    size INTEGER NOT NULL DEFAULT 0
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
        // Work from the canonical root everywhere: containment checks must not
        // be fooled by symlinked path components (e.g. /tmp on macOS).
        let root = crate::index::canonical_root(root);
        let dir = root.join(".seam");
        std::fs::create_dir_all(&dir).map_err(|e| SeamError::io(dir.display().to_string(), e))?;
        let db = dir.join("seam.db");
        // The index holds only contract metadata (never .env values), but keep
        // it owner-only anyway (unix): .seam dir 0700, db file created 0600.
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| SeamError::io(dir.display().to_string(), e))?;
            // create with mode 0600 so the file is never briefly world-readable
            std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false) // never clobber an existing index
                .mode(0o600)
                .open(&db)
                .map_err(|e| SeamError::io(db.display().to_string(), e))?;
        }
        let mut conn = Connection::open(&db)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // tighten a pre-existing db file that may have a looser mode
            std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| SeamError::io(db.display().to_string(), e))?;
        }
        // busy_timeout FIRST: switching journal_mode takes a lock and must be
        // able to wait for a concurrent connection instead of failing instantly
        // with SQLITE_BUSY. Then WAL + NORMAL, so concurrent readers/writer
        // across the MCP server process and hook processes never lock up.
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;
        // Setting journal_mode=WAL can still race a concurrently-opened
        // connection holding the lock (busy_timeout does not always apply to
        // journal-mode switches), so re-check the mode and retry briefly;
        // once the db is in WAL the switch is a no-op.
        for attempt in 0..50u8 {
            let mode: String = conn
                .pragma_query_value(None, "journal_mode", |r| r.get(0))
                .unwrap_or_default();
            if mode.eq_ignore_ascii_case("wal") {
                break;
            }
            match conn.pragma_update(None, "journal_mode", "WAL") {
                Ok(()) => break,
                Err(e) if attempt + 1 < 50 => {
                    tracing::debug!(error = %e, attempt, "journal_mode=WAL busy, retrying");
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        "could not set journal_mode=WAL; continuing with busy_timeout only"
                    );
                }
            }
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        // Migrate pre-`size` databases: add the column if it is missing.
        let has_size: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('files') WHERE name = 'size'",
            [],
            |r| r.get(0),
        )?;
        if !has_size {
            conn.execute_batch("ALTER TABLE files ADD COLUMN size INTEGER NOT NULL DEFAULT 0;")?;
        }
        // Invalidate cached rows whenever the cache schema/extraction contract
        // version changed. The wipe runs in an IMMEDIATE transaction so two
        // processes opening an old index concurrently cannot interleave.
        let cache_version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if cache_version != CACHE_SCHEMA_VERSION {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute_batch("DELETE FROM nodes; DELETE FROM files;")?;
            tx.pragma_update(None, "user_version", CACHE_SCHEMA_VERSION)?;
            tx.commit()?;
        }
        Ok(Store { root, conn })
    }

    /// Absolute path of the SQLite file (used by tests to prove secrets are
    /// never persisted on disk).
    pub fn db_path(&self) -> PathBuf {
        self.root.join(".seam").join("seam.db")
    }

    /// Index one repo-relative file. Returns Ok(true) if the file changed.
    pub fn index_file(&mut self, rel: &str) -> Result<bool> {
        let joined = self.root.join(rel);
        // Defense in depth: resolve symlinks immediately before touching the
        // filesystem and reject anything that lands outside the canonical
        // workspace root (a symlink inside the repo must not let us read
        // outside the root).
        let abs = match std::fs::canonicalize(&joined) {
            Ok(c) if c.starts_with(&self.root) => c,
            Ok(_) => {
                // resolves outside the workspace root (e.g. a symlink): skip
                // cleanly rather than aborting the whole index pass
                tracing::warn!(
                    file = rel,
                    "skipping path that resolves outside the workspace root"
                );
                self.remove_file(rel)?;
                return Ok(false);
            }
            Err(_) => joined, // not on disk: handled by the metadata check below
        };
        let meta = match std::fs::metadata(&abs) {
            Ok(m) => m,
            Err(_) => {
                // deleted (or unreadable): purge its nodes
                self.remove_file(rel)?;
                return Ok(true);
            }
        };
        if !meta.is_file() {
            self.remove_file(rel)?;
            return Ok(true);
        }
        let size = meta.len();
        if size > MAX_FILE_BYTES {
            tracing::debug!(file = rel, size, "skipping file over the 1MB parse cap");
            self.remove_file(rel)?;
            return Ok(false);
        }
        // Nanosecond precision: whole-second mtimes would miss same-size edits
        // written within the same second (common in hook/save loops).
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
            .unwrap_or(0);

        // Fast path: same mtime AND size as last index => content unchanged,
        // skip the read + hash entirely (this is what makes hook re-indexing
        // of untouched files free).
        let prev: Option<(String, i64, i64)> = self
            .conn
            .query_row(
                "SELECT hash, mtime, size FROM files WHERE path = ?1",
                params![rel],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        if let Some((hash, pmtime, psize)) = &prev {
            if *pmtime == mtime && *psize == size as i64 && !hash.is_empty() {
                return Ok(false);
            }
        }

        let raw = match std::fs::read(&abs) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Vanished between metadata() and read(): purge instead of
                // aborting the whole repo index pass.
                self.remove_file(rel)?;
                return Ok(true);
            }
            Err(e) => return Err(SeamError::io(abs.display().to_string(), e)),
        };
        let hash = blake3::hash(&raw).to_hex().to_string();
        if prev.as_ref().map(|(h, _, _)| h.as_str()) == Some(hash.as_str()) {
            // content identical (mtime touched only): refresh mtime/size row
            self.conn.execute(
                "UPDATE files SET mtime = ?1, size = ?2 WHERE path = ?3",
                params![mtime, size as i64, rel],
            )?;
            return Ok(false);
        }
        let text = String::from_utf8_lossy(&raw).into_owned();
        let lang = lang_for(Path::new(rel))
            .map(|l| l.as_str().to_string())
            .unwrap_or_default();

        let nodes = extract::extract_file(rel, &text);
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM nodes WHERE file = ?1", params![rel])?;
        for n in &nodes {
            tx.execute(
                "INSERT OR REPLACE INTO nodes (id, kind, lang, file, line, name, shape, detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    n.id,
                    n.kind.as_str(),
                    n.lang,
                    n.file,
                    n.line as i64,
                    n.name,
                    n.shape,
                    n.detail
                ],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO files (path, hash, lang, mtime, size) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![rel, hash, lang, mtime, size as i64],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn remove_file(&mut self, rel: &str) -> Result<()> {
        // Atomic: nodes and the files row disappear together so a concurrent
        // reader never observes an orphaned half-deleted contract.
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM nodes WHERE file = ?1", params![rel])?;
        tx.execute("DELETE FROM files WHERE path = ?1", params![rel])?;
        tx.commit()?;
        Ok(())
    }

    /// Walk the whole repo and index every changed file. Returns number changed.
    pub fn index_repo(&mut self) -> Result<usize> {
        Ok(self.index_repo_counted()?.0)
    }

    /// Full incremental index: index all files and purge stale entries.
    /// This is the recommended entry point for hook execution.
    /// Returns (files_changed, files_purged).
    pub fn index_repo_and_purge(&mut self) -> Result<(usize, usize)> {
        self.index_repo_counted()
    }

    fn index_repo_counted(&mut self) -> Result<(usize, usize)> {
        let files = crate::index::walk_files(&self.root);
        let mut changed = 0;
        // Collect current files for stale entry detection
        let current_files: std::collections::HashSet<String> = files
            .iter()
            .filter_map(|f| {
                let rel = f
                    .strip_prefix(&self.root)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                if rel.is_empty() {
                    None
                } else {
                    Some(rel)
                }
            })
            .collect();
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
        // Purge stale entries for deleted/renamed files
        let purged = self.purge_stale_entries(&current_files)?;
        Ok((changed, purged))
    }

    /// Returns the set of files currently indexed in the database.
    /// Used for incremental GC to identify stale entries.
    pub fn current_files(&self) -> Result<std::collections::HashSet<String>> {
        let mut stmt = self.conn.prepare("SELECT path FROM files")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let files: std::collections::HashSet<String> = rows
            .collect::<std::result::Result<Vec<_>, _>>()?
            .into_iter()
            .collect();
        Ok(files)
    }

    /// Purge nodes and files entries for paths no longer in the repo.
    /// This must be called after indexing to detect deleted/renamed files.
    pub fn purge_stale_entries(
        &mut self,
        current_files: &std::collections::HashSet<String>,
    ) -> Result<usize> {
        let mut purged = 0;
        // Get all tracked files from the database
        let tracked: std::collections::HashSet<String> = self
            .conn
            .prepare("SELECT path FROM files")?
            .query_map([], |r| r.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .collect();

        // Find stale files (tracked but not in current scan)
        let stale: Vec<String> = tracked.difference(current_files).cloned().collect();

        for path in stale {
            // Deleting the row only touches SQLite, never the filesystem, so a
            // path that no longer resolves inside the workspace (a retargeted
            // symlink or a `..` segment) must still be purged: skipping it
            // would leak its contract nodes into every later diff.
            let escapes_root = std::fs::canonicalize(self.root.join(&path))
                .is_ok_and(|abs_path| !abs_path.starts_with(&self.root));
            tracing::debug!(
                file = %path,
                escapes_root,
                "purging stale index entry (deleted/renamed file)"
            );
            self.remove_file(&path)?;
            purged += 1;
        }

        Ok(purged)
    }

    pub fn all_nodes(&self) -> Result<Vec<ContractNode>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, lang, file, line, name, shape, detail FROM nodes ORDER BY file, line",
        )?;
        let rows = stmt.query_map([], |r| {
            let kind_raw: String = r.get(1)?;
            let Some(kind) = NodeKind::parse(&kind_raw) else {
                // skip unknown/corrupt kinds rather than misclassifying them as routes
                return Ok(None);
            };
            Ok(Some(ContractNode {
                id: r.get(0)?,
                kind,
                lang: r.get(2)?,
                file: r.get(3)?,
                line: r.get::<_, i64>(4)? as u32,
                name: r.get(5)?,
                shape: r.get(6)?,
                detail: r.get(7)?,
            }))
        })?;
        let mut out = Vec::new();
        for row in rows {
            if let Some(node) = row? {
                out.push(node);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "seam-core-db-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// A file that was indexed and is later replaced by a symlink pointing
    /// outside the workspace is dropped from the walk (symlinks are not
    /// followed), so it can only be cleaned up by the stale-entry purge. The
    /// purge must delete the DB rows even though the path now resolves outside
    /// the root: `remove_file` only touches SQLite, never the filesystem, so
    /// skipping it would leak stale contract nodes forever.
    #[cfg(unix)]
    #[test]
    fn stale_rows_that_now_resolve_outside_root_are_purged() {
        use std::os::unix::fs::symlink;

        let root = temp_root("purge-symlink");
        let outside = temp_root("purge-symlink-outside");
        std::fs::write(outside.join("secret.ts"), "fetch('/api/outside');\n").unwrap();
        std::fs::write(root.join("api.ts"), "fetch('/api/v1');\n").unwrap();

        let mut store = Store::open(&root).unwrap();
        store.index_repo().unwrap();
        assert!(store
            .all_nodes()
            .unwrap()
            .iter()
            .any(|n| n.name == "GET /api/v1"));

        // Replace the indexed file with a symlink escaping the workspace.
        std::fs::remove_file(root.join("api.ts")).unwrap();
        symlink(outside.join("secret.ts"), root.join("api.ts")).unwrap();

        store.index_repo().unwrap();
        assert!(
            store.all_nodes().unwrap().is_empty(),
            "stale nodes for a path resolving outside the root must be purged"
        );

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    /// `index_repo_and_purge` promises `(files_changed, files_purged)`; the
    /// purge count must reflect rows actually removed by the call.
    #[test]
    fn index_repo_and_purge_reports_purged_count() {
        let root = temp_root("purge-count");
        std::fs::write(root.join("api.ts"), "fetch('/api/v1');\n").unwrap();

        let mut store = Store::open(&root).unwrap();
        assert_eq!(store.index_repo_and_purge().unwrap(), (1, 0));

        std::fs::remove_file(root.join("api.ts")).unwrap();
        assert_eq!(
            store.index_repo_and_purge().unwrap(),
            (0, 1),
            "a deleted file must be reported as purged"
        );
        assert!(store.all_nodes().unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Empty index + empty repo must be a clean no-op (no panic, no purge).
    #[test]
    fn empty_repo_and_empty_db_purge_cleanly() {
        let root = temp_root("purge-empty");
        let mut store = Store::open(&root).unwrap();
        assert_eq!(store.index_repo_and_purge().unwrap(), (0, 0));
        assert!(store.all_nodes().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stale_cache_version_purges_index_on_open() {
        let root = std::env::temp_dir().join(format!(
            "seam-core-db-version-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("api.ts"), "fetch('/api/v1');\n").unwrap();

        let db_path;
        {
            let mut store = Store::open(&root).unwrap();
            store.index_repo().unwrap();
            assert!(!store.all_nodes().unwrap().is_empty());
            db_path = store.db_path();
        }

        // Simulate an index produced by an older cache/extraction version.
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "user_version", 1i64).unwrap();
        }

        let mut reopened = Store::open(&root).unwrap();
        assert!(
            reopened.all_nodes().unwrap().is_empty(),
            "stale cache version must purge old rows"
        );
        assert_eq!(reopened.index_repo().unwrap(), 1);
        assert!(reopened
            .all_nodes()
            .unwrap()
            .iter()
            .any(|n| n.name == "GET /api/v1"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
