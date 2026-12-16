//! Hardening tests required by the production-grade audit:
//! (a) `.env` values are never persisted in SQLite nor leaked in tool/hook output,
//! (b) paths resolving outside the workspace root are rejected,
//! (c) files larger than 1MB are skipped cleanly,
//! (d) concurrent hook + verify access to SQLite never yields lock errors.

use seam_core::db::Store;
use seam_core::diff;
use seam_core::index::{canonical_root, resolve_in_root};
use seam_core::ir::NodeKind;
use seam_mcp::hook::handle_payload;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

fn temp_root(tag: &str) -> PathBuf {
    let dst = std::env::temp_dir().join(format!("seam-hardening-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dst);
    fs::create_dir_all(&dst).unwrap();
    dst.canonicalize().unwrap()
}

fn hook_payload(root: &Path, file_path: &str) -> String {
    serde_json::json!({
        "cwd": root,
        "tool_input": { "file_path": file_path },
    })
    .to_string()
}

// (a) .env values never reach SQLite or any output payload — only keys are kept.
#[test]
fn env_values_never_persisted_or_leaked() {
    let root = temp_root("env-secret");
    let secret = "hunter2supersecret-value";
    fs::write(
        root.join(".env"),
        format!("SECRET={secret}\nAPI_URL=https://example.test\n"),
    )
    .unwrap();
    fs::write(
        root.join("app.ts"),
        "const s = process.env.SECRET;\nfetch('/api/thing');\n",
    )
    .unwrap();

    let mut store = Store::open(&root).unwrap();
    store.index_repo().unwrap();
    let nodes = store.all_nodes().unwrap();

    // the KEY is extracted (EnvRead node) ...
    assert!(
        nodes
            .iter()
            .any(|n| n.kind == NodeKind::EnvRead && n.name == "SECRET"),
        "expected EnvRead node for SECRET, got: {:?}",
        nodes.iter().map(|n| (&n.kind, &n.name)).collect::<Vec<_>>()
    );
    // ... but no node field ever contains the value
    for n in &nodes {
        for field in [&n.id, &n.name, &n.shape, &n.detail, &n.lang, &n.file] {
            assert!(
                !field.contains(secret),
                "secret leaked into node field: {field}"
            );
        }
    }

    // raw SQLite files (db + WAL) must not contain the value either
    for suffix in ["", "-wal", "-shm"] {
        let p = root.join(".seam").join(format!("seam.db{suffix}"));
        if p.exists() {
            let bytes = fs::read(&p).unwrap();
            assert!(
                !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
                "secret persisted in {}",
                p.display()
            );
        }
    }

    // hook output must not contain it either
    let out = handle_payload(&hook_payload(&root, &root.join(".env").to_string_lossy())).unwrap();
    assert!(
        !out.contains(secret),
        "secret leaked into hook output: {out}"
    );

    let _ = fs::remove_dir_all(&root);
}

// (b) path sandboxing: inputs resolving outside the workspace root are rejected.
#[test]
fn paths_outside_workspace_root_are_rejected() {
    let root = temp_root("escape");
    fs::write(root.join("a.ts"), "fetch('/api/a');\n").unwrap();

    let outside =
        std::env::temp_dir().join(format!("seam-escape-outside-{}.ts", std::process::id()));
    fs::write(&outside, "fetch('/api/secret');\n").unwrap();

    // direct API: absolute path outside root, and `..` traversal, both error
    assert!(resolve_in_root(&root, &outside.to_string_lossy()).is_err());
    let rel_escape = format!(
        "{}/../{}",
        root.display(),
        outside.file_name().unwrap().to_string_lossy()
    );
    assert!(resolve_in_root(&root, &rel_escape).is_err());
    // paths inside the root still resolve
    assert!(resolve_in_root(&root, "a.ts").is_ok());
    assert!(resolve_in_root(&root, &root.join("a.ts").to_string_lossy()).is_ok());

    // hook payload pointing outside the root: skipped silently (no error, no output)
    let out = handle_payload(&hook_payload(&root, &outside.to_string_lossy())).unwrap();
    assert!(
        out.is_empty(),
        "outside-root hook payload must produce no output, got: {out}"
    );
    let out = handle_payload(&hook_payload(&root, &rel_escape)).unwrap();
    assert!(out.is_empty());

    // and nothing from outside was indexed
    let mut store = Store::open(&root).unwrap();
    store.index_repo().unwrap();
    let nodes = store.all_nodes().unwrap();
    assert!(nodes.iter().all(|n| !n.file.contains("escape-outside")));

    let _ = fs::remove_file(&outside);
    let _ = fs::remove_dir_all(&root);
}

// (c) files larger than 1MB are skipped before tree-sitter, cleanly.
#[test]
fn files_over_1mb_are_skipped() {
    let root = temp_root("bigfile");
    let mut big = String::from("fetch('/api/big');\n");
    while big.len() <= 1024 * 1024 {
        big.push_str("// padding padding padding padding padding padding padding\n");
    }
    big.push_str("fetch('/api/big2');\n");
    assert!(big.len() > 1024 * 1024);
    fs::write(root.join("big.ts"), &big).unwrap();
    fs::write(root.join("small.ts"), "fetch('/api/small');\n").unwrap();

    let mut store = Store::open(&root).unwrap();
    let changed = store.index_repo().unwrap();
    assert!(changed >= 1, "small.ts should have been indexed");
    let nodes = store.all_nodes().unwrap();
    assert!(
        nodes.iter().any(|n| n.file == "small.ts"),
        "small.ts nodes missing"
    );
    assert!(
        nodes.iter().all(|n| n.file != "big.ts"),
        "1MB+ file must be skipped before tree-sitter"
    );

    // re-index: unchanged files hit the (mtime,size) fast path, big.ts stays skipped
    let changed_again = store.index_repo().unwrap();
    assert_eq!(changed_again, 0, "second index pass should change nothing");

    let _ = fs::remove_dir_all(&root);
}

// a symlink inside the repo that resolves outside the workspace root must be
// skipped cleanly — its target is never read or indexed
#[cfg(unix)]
#[test]
fn symlink_escaping_root_is_skipped() {
    use std::os::unix::fs::symlink;
    let root = temp_root("symlink");
    fs::write(root.join("real.ts"), "fetch('/api/real');\n").unwrap();
    let outside =
        std::env::temp_dir().join(format!("seam-symlink-target-{}.ts", std::process::id()));
    fs::write(&outside, "fetch('/api/secret-outside');\n").unwrap();
    symlink(&outside, root.join("evil.ts")).unwrap();

    let mut store = Store::open(&root).unwrap();
    store.index_repo().unwrap();
    // direct index of the symlink (hook path): skipped, target never read
    let changed = store.index_file("evil.ts").unwrap();
    assert!(!changed, "symlink escaping the root must not be indexed");
    let nodes = store.all_nodes().unwrap();
    assert!(nodes.iter().any(|n| n.file == "real.ts"));
    assert!(nodes.iter().all(|n| !n.name.contains("secret-outside")));

    let _ = fs::remove_file(&outside);
    let _ = fs::remove_dir_all(&root);
}

// (d) concurrent hook + verify SQLite access: WAL + busy_timeout must prevent
// SQLITE_BUSY / lock errors under parallel readers and writers.
#[test]
fn concurrent_hook_and_verify_access_has_no_lock_errors() {
    let root = temp_root("concurrent");
    fs::write(
        root.join("a.ts"),
        "fetch('/api/a');\nconst x = process.env.A_KEY;\n",
    )
    .unwrap();
    fs::write(
        root.join("b.rs"),
        "#[get(\"/api/a\")]\nasync fn a() {}\nfn main() { let _ = std::env::var(\"A_KEY\"); }\n",
    )
    .unwrap();
    fs::write(
        root.join("schema.sql"),
        "CREATE TABLE t (id INTEGER PRIMARY KEY);\n",
    )
    .unwrap();
    fs::write(root.join(".env"), "A_KEY=somevalue\n").unwrap();
    let root = canonical_root(&root);

    let mut handles = Vec::new();
    for _ in 0..4 {
        let r = root.clone();
        handles.push(thread::spawn(move || {
            let mut store = Store::open(&r).unwrap();
            for _ in 0..5 {
                store.index_repo().unwrap();
                let nodes = store.all_nodes().unwrap();
                let mm = diff::verify(&nodes);
                let _ = mm.len();
            }
        }));
    }
    // meanwhile hammer the hook path, which opens its own Store per payload
    for i in 0..10 {
        let rel = if i % 2 == 0 { "a.ts" } else { "b.rs" };
        let fp = root.join(rel).to_string_lossy().to_string();
        let out = handle_payload(&hook_payload(&root, &fp)).unwrap();
        let _ = out;
    }
    for h in handles {
        h.join().unwrap();
    }

    let _ = fs::remove_dir_all(&root);
}

// Extra adversarial path sandboxing: nested traversal, both separators in CLI
// filters, symlinked directories, and non-existent in-root paths.
#[test]
fn path_traversal_variants_and_symlink_directories_are_rejected() {
    let root = temp_root("traversal-variants");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("sub/ok.ts"), "fetch('/api/ok');\n").unwrap();

    // lexical traversal through nested segments is rejected
    assert!(resolve_in_root(&root, "../escape.ts").is_err());
    assert!(resolve_in_root(&root, "sub/../../escape.ts").is_err());
    assert!(resolve_in_root(&root, "/etc/passwd").is_err());
    // a missing path that stays inside root resolves cleanly without duplicate root
    let inside = resolve_in_root(&root, "newdir/new.ts").unwrap();
    assert_eq!(inside, root.join("newdir/new.ts"));
    assert!(inside.starts_with(&root));

    // symlinked directory pointing outside the root must never be followed
    let outside_dir = std::env::temp_dir().join(format!("seam-outside-dir-{}", std::process::id()));
    let _ = fs::remove_dir_all(&outside_dir);
    fs::create_dir_all(&outside_dir).unwrap();
    fs::write(
        outside_dir.join("secret.ts"),
        "fetch('/api/outside-secret');\nconst x = process.env.OUTSIDE_SECRET;\n",
    )
    .unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&outside_dir, root.join("linked-dir")).unwrap();
        // canonicalization resolves the symlinked directory outside the root
        assert!(resolve_in_root(&root, "linked-dir/secret.ts").is_err());

        let mut store = Store::open(&root).unwrap();
        let changed = store.index_file("linked-dir/secret.ts").unwrap();
        assert!(!changed, "symlinked dir target must not be indexed");
        store.index_repo().unwrap();
        let nodes = store.all_nodes().unwrap();
        assert!(
            nodes
                .iter()
                .all(|n| !n.file.contains("linked-dir") && !n.name.contains("outside-secret")),
            "outside content leaked into index: {nodes:?}"
        );

        let payload = hook_payload(&root, &root.join("linked-dir/secret.ts").to_string_lossy());
        let out = handle_payload(&payload).unwrap();
        assert!(out.is_empty(), "symlink escape hook output: {out}");
    }

    // both `/` and `\` traversal filters are rejected by the CLI before indexing
    for bad in ["../escape.ts", "sub/../../escape.ts", "..\\escape.ts"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_seam-mcp"))
            .args(["verify", "--root"])
            .arg(&root)
            .args(["--paths", bad])
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "verify accepted traversal filter {bad:?}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("must stay inside the workspace root"),
            "unexpected stderr for {bad:?}: {stderr}"
        );
    }

    let _ = fs::remove_dir_all(&outside_dir);
    let _ = fs::remove_dir_all(&root);
}

// Malformed UTF-8 / binary payloads and deeply nested directories are indexed
// (or skipped) cleanly — no panics, no invalid output, stable re-index.
#[test]
fn malformed_utf8_binary_files_and_deep_dirs_are_safe() {
    let root = temp_root("malformed-deep");

    // deeply nested directory tree (40 levels)
    let mut deep = root.clone();
    for i in 0..40 {
        deep = deep.join(format!("d{i:02}"));
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(
        deep.join("deep.ts"),
        "const k = process.env.DEEP_KEY;\nfetch('/api/deep');\n",
    )
    .unwrap();

    // invalid UTF-8 bytes mixed into source-looking files
    fs::write(
        root.join("bad_utf8.ts"),
        [
            b"const k = process.env.BAD_KEY;\nfetch('/api/bad');\n".as_slice(),
            &[0xff, 0xfe, 0x00, 0x80],
            b"\n// trailing\n".as_slice(),
        ]
        .concat(),
    )
    .unwrap();
    fs::write(
        root.join("binary.sql"),
        [0xde, 0xad, 0xbe, 0xef, 0x00, 0xff, b'\n', b'X', b'X', b'\n'],
    )
    .unwrap();
    fs::write(
        root.join("image.png"),
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0xff],
    )
    .unwrap();

    let mut store = Store::open(&root).unwrap();
    let changed = store.index_repo().unwrap();
    assert!(changed >= 1, "deep.ts should have been indexed");

    let nodes = store.all_nodes().unwrap();
    let deep_rel = format!(
        "{}/deep.ts",
        (0..40)
            .map(|i| format!("d{i:02}"))
            .collect::<Vec<_>>()
            .join("/")
    );
    assert!(
        nodes
            .iter()
            .any(|n| n.file == deep_rel && n.name.contains("/api/deep")),
        "deep nested file nodes missing; files: {:?}",
        nodes.iter().map(|n| &n.file).collect::<HashSet<_>>()
    );
    // every field already lives in Rust Strings (valid UTF-8); verify is stable
    let _ = diff::verify(&nodes);
    let _ = diff::seam_map(&nodes);
    let changed_again = store.index_repo().unwrap();
    assert_eq!(
        changed_again, 0,
        "second pass over malformed files should be stable"
    );

    let _ = fs::remove_dir_all(&root);
}

// The hook command always exits 0 and keeps stdout empty even when stdin is
// oversized or not valid JSON; errors belong on stderr only.
#[test]
fn hook_command_handles_oversized_and_malformed_stdin() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let root = temp_root("hook-bad-stdin");
    let bin = env!("CARGO_BIN_EXE_seam-mcp");

    for payload in [
        vec![b'{'; 1024 * 1024 + 4096], // over the 1MB read cap
        b"not json at all".to_vec(),
    ] {
        let mut child = Command::new(bin)
            .arg("hook-post-edit")
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&payload).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "hook must exit 0 on bad stdin, got {:?}",
            out.status
        );
        assert!(
            out.stdout.is_empty(),
            "hook stdout must stay empty on bad stdin, got: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    let _ = fs::remove_dir_all(&root);
}

// Hook contract: even invalid UTF-8 on stdin must not escape as a non-zero
// exit code (the hook must always exit 0 and log errors to stderr only).
#[test]
fn hook_command_invalid_utf8_stdin_exits_zero() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let root = temp_root("hook-invalid-utf8");
    let bin = env!("CARGO_BIN_EXE_seam-mcp");
    let mut child = Command::new(bin)
        .arg("hook-post-edit")
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"not json at all \xff\xfe")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "hook must exit 0 on invalid-UTF-8 stdin, got {:?} (stderr: {})",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty(), "hook stdout must stay empty");

    let _ = fs::remove_dir_all(&root);
}
