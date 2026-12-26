//! Regression test: a monorepo with a shared types package must not report
//! false-positive drift when backend structs, shared types, and frontend
//! interfaces agree.

use seam_core::db::Store;
use seam_core::diff;
use std::path::{Path, PathBuf};

fn fixture_src() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/monorepo-shared-types")
        .canonicalize()
        .expect("monorepo-shared-types fixture must exist")
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".seam" || name == ".git" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &dst.join(&name));
        } else {
            std::fs::copy(&path, dst.join(&name)).unwrap();
        }
    }
}

#[test]
fn monorepo_shared_types_produce_no_false_positives() {
    let src = fixture_src();
    let root =
        std::env::temp_dir().join(format!("seam-mcp-test-shared-types-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    copy_dir(&src, &root);

    let mut store = Store::open(&root).unwrap();
    store.index_repo().unwrap();
    let nodes = store.all_nodes().unwrap();
    let mismatches = diff::verify(&nodes);

    let _ = std::fs::remove_dir_all(&root);

    assert!(
        mismatches.is_empty(),
        "shared types should not produce drift warnings, got: {mismatches:?}"
    );
}
