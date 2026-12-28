//! Integration tests for `seam-mcp verify --format sarif` (SARIF v2.1.0).
//!
//! Runs the built CLI against a temp copy of `examples/polyglot-commerce` and an
//! empty root, asserting the SARIF document shape, primary/related locations,
//! and the `--fail-on` exit-code matrix. Each test copies the fixture so the
//! shared example tree and its `.seam/` cache are never written to.

use std::path::{Path, PathBuf};
use std::process::Output;

fn fixture_src() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/polyglot-commerce")
        .canonicalize()
        .unwrap()
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name == ".seam" || name == ".git" {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &dst.join(&name));
        } else {
            std::fs::copy(&p, dst.join(&name)).unwrap();
        }
    }
}

fn temp_polyglot(tag: &str) -> PathBuf {
    let dst = std::env::temp_dir().join(format!("seam-mcp-sarif-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dst);
    copy_dir(&fixture_src(), &dst);
    dst
}

fn run_verify(root: &Path, args: &[&str]) -> Output {
    let bin = env!("CARGO_BIN_EXE_seam-mcp");
    let mut cmd = std::process::Command::new(bin);
    cmd.args(["verify", "--root"]).arg(root).args(args);
    cmd.output().expect("run seam-mcp verify")
}

/// Parse stdout as SARIF and assert the stable top-level/run fields.
fn sarif_doc(out: &Output) -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout must be valid JSON ({e}); stdout={}",
            String::from_utf8_lossy(&out.stdout)
        )
    });
    assert_eq!(v["version"], "2.1.0", "not SARIF 2.1.0: {v}");
    assert!(
        v["$schema"].as_str().unwrap_or("").contains("sarif-2.1.0"),
        "unexpected $schema: {:?}",
        v["$schema"]
    );
    let runs = v["runs"].as_array().expect("runs array");
    assert_eq!(runs.len(), 1, "expected exactly one run: {v}");
    assert_eq!(runs[0]["tool"]["driver"]["name"], "seam-mcp");
    v
}

#[test]
fn sarif_polyglot_four_results_with_locations() {
    let root = temp_polyglot("four");
    let out = run_verify(&root, &["--format", "sarif"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "default fail-on=none must exit 0; stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let v = sarif_doc(&out);
    let results = v["runs"][0]["results"].as_array().expect("results array");
    assert_eq!(results.len(), 4, "expected 4 results: {v}");

    let rule_ids: Vec<&str> = results
        .iter()
        .filter_map(|r| r["ruleId"].as_str())
        .collect();
    for expected in ["FIELD_REMOVED", "MISSING_ENV_KEY", "TYPE_MISMATCH"] {
        assert!(
            rule_ids.contains(&expected),
            "missing ruleId {expected} in {rule_ids:?}"
        );
    }

    // Order.coupon_code nullability warning: consumer is the primary location,
    // the producer (backend) side is carried in relatedLocations.
    let coupon = results
        .iter()
        .find(|r| {
            r["message"]["text"]
                .as_str()
                .unwrap_or("")
                .contains("coupon_code")
        })
        .expect("coupon_code result");
    assert_eq!(coupon["ruleId"], "TYPE_MISMATCH");
    assert_eq!(coupon["level"], "warning");

    let primary = &coupon["locations"][0]["physicalLocation"];
    let uri = primary["artifactLocation"]["uri"].as_str().unwrap();
    assert!(
        uri.ends_with("frontend/src/schemas.ts"),
        "primary uri should be the consumer schemas.ts, got {uri}"
    );
    assert_eq!(primary["region"]["startLine"], 20);

    let related = &coupon["relatedLocations"][0]["physicalLocation"];
    let ruri = related["artifactLocation"]["uri"].as_str().unwrap();
    assert!(
        ruri.ends_with("go-gateway/types.go"),
        "related uri should be the producer types.go, got {ruri}"
    );
    assert_eq!(related["region"]["startLine"], 17);

    // Both severities are present and mapped to the SARIF level vocabulary.
    assert!(results.iter().any(|r| r["level"] == "error"));
    assert!(results.iter().any(|r| r["level"] == "warning"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sarif_clean_empty_root_emits_empty_results() {
    let empty = std::env::temp_dir().join(format!(
        "seam-mcp-sarif-empty-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&empty);
    std::fs::create_dir_all(&empty).unwrap();

    let out = run_verify(&empty, &["--format", "sarif", "--fail-on", "warning"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "clean repo exits 0 even at the strictest threshold; stdout={}",
        String::from_utf8_lossy(&out.stdout)
    );

    let v = sarif_doc(&out);
    let results = v["runs"][0]["results"].as_array().expect("results array");
    assert!(results.is_empty(), "clean repo must emit results: []: {v}");

    let _ = std::fs::remove_dir_all(&empty);
}

#[test]
fn sarif_fail_on_matrix_keeps_output_and_exit_codes() {
    let root = temp_polyglot("failon");

    // Errors present + threshold error -> exit 1, SARIF still printed (4 results).
    let out = run_verify(&root, &["--format", "sarif", "--fail-on", "error"]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected exit 1 when error threshold is met; stdout={}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v = sarif_doc(&out);
    assert_eq!(
        v["runs"][0]["results"].as_array().unwrap().len(),
        4,
        "SARIF output must still be printed when --fail-on trips"
    );

    // Warning-only filter removes the two errors; the error threshold is then
    // unmet -> exit 0, and the SARIF document holds only the two warnings.
    let out = run_verify(
        &root,
        &[
            "--format",
            "sarif",
            "--severity",
            "warning",
            "--fail-on",
            "error",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "filtered warnings must not trip --fail-on error; stdout={}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v = sarif_doc(&out);
    let results = v["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "expected two warning results: {v}");
    assert!(results.iter().all(|r| r["level"] == "warning"));

    // The same filtered warnings meet the warning threshold -> exit 1.
    let out = run_verify(
        &root,
        &[
            "--format",
            "sarif",
            "--severity",
            "warning",
            "--fail-on",
            "warning",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    let v = sarif_doc(&out);
    assert_eq!(
        v["runs"][0]["results"].as_array().unwrap().len(),
        2,
        "warning threshold on filtered warnings exits 1 with SARIF printed"
    );

    let _ = std::fs::remove_dir_all(&root);
}
