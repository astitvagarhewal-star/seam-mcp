//! Day 14 perf gate. Single sequential test so its own measurements don't
//! contend with each other; timings use min-of-N (least noise) and thresholds
//! are enforced only for release builds (`cargo test --release`), where
//! `CARGO_BIN_EXE_seam-mcp` points at the optimized binary. Plain `cargo test`
//! prints the same numbers without asserting.
//!
//! Gates (budgets documented in docs/ARCHITECTURE.md): warm `verify` < 30ms on the fixture, process
//! cold start < 15ms, `hook-post-edit` (incl. process start) < 15ms,
//! peak RSS < 25MB, stripped release binary < 20MB.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const GATE: bool = !cfg!(debug_assertions);

fn fixture_src() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/broken-fullstack")
        .canonicalize()
        .unwrap()
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name == ".seam" || name == ".git" || name == "target" {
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

fn temp_fixture(tag: &str) -> PathBuf {
    let dst = std::env::temp_dir().join(format!("seam-mcp-perf-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dst);
    copy_dir(&fixture_src(), &dst);
    dst
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_seam-mcp")
}

/// Run `seam-mcp verify --root <dir>`, return wall time (spawn -> exit).
fn timed_verify(root: &Path) -> Duration {
    let t = Instant::now();
    let out = Command::new(bin())
        .args(["verify", "--root"])
        .arg(root)
        .output()
        .unwrap();
    let dt = t.elapsed();
    assert!(
        out.status.success(),
        "verify failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    dt
}

fn min_of(samples: impl Iterator<Item = Duration>) -> Duration {
    samples.min().unwrap_or(Duration::ZERO)
}

#[test]
fn perf_gate() {
    let root = temp_fixture("gate");

    // full cold index (no .seam yet) — info only, not gated
    let cold_index = timed_verify(&root);
    eprintln!("perf: full cold index (info only) = {cold_index:?}");

    // warm verify < 30ms
    let warm = min_of((0..7).map(|_| timed_verify(&root)));
    eprintln!("perf: warm verify, min of 7 = {warm:?}");
    if GATE {
        assert!(
            warm < Duration::from_millis(30),
            "warm verify {warm:?} >= 30ms"
        );
    }

    // cold process start against warm index: fresh process, spawn -> exit < 15ms
    let cold_start = min_of((0..7).map(|_| timed_verify(&root)));
    eprintln!("perf: cold process start (warm db), min of 7 = {cold_start:?}");
    if GATE {
        assert!(
            cold_start < Duration::from_millis(15),
            "cold start {cold_start:?} >= 15ms"
        );
    }

    // hook-post-edit incl. process start < 15ms
    let payload = serde_json::json!({
        "cwd": root,
        "tool_name": "Edit",
        "tool_input": { "file_path": root.join("frontend/src/api.ts") }
    })
    .to_string();
    let mut hook_samples = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        let mut child = Command::new(bin())
            .arg("hook-post-edit")
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let dt = t.elapsed();
        assert!(
            out.status.success(),
            "hook failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        hook_samples.push(dt);
    }
    let hook = min_of(hook_samples.into_iter());
    eprintln!("perf: hook-post-edit (incl. process start), min of 3 = {hook:?}");
    if GATE {
        assert!(
            hook < Duration::from_millis(15),
            "hook-post-edit {hook:?} >= 15ms"
        );
    }

    // peak RSS < 25MB (Linux: poll VmHWM high-water mark until exit)
    #[cfg(target_os = "linux")]
    {
        let mut child = Command::new(bin())
            .args(["verify", "--root"])
            .arg(&root)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut peak_kb = 0u64;
        while child.try_wait().unwrap().is_none() {
            if let Ok(status) = std::fs::read_to_string(format!("/proc/{}/status", child.id())) {
                for line in status.lines() {
                    if let Some(rest) = line.strip_prefix("VmHWM:") {
                        if let Some(kb) = rest.trim().strip_suffix("kB") {
                            peak_kb = peak_kb.max(kb.trim().parse().unwrap_or(0));
                        }
                    }
                }
            }
        }
        eprintln!(
            "perf: peak RSS = {peak_kb} kB ({:.1} MB)",
            peak_kb as f64 / 1024.0
        );
        if GATE {
            assert!(peak_kb < 25 * 1024, "peak RSS {peak_kb} kB >= 25MB");
        }
    }

    // stripped release binary < 20MB
    let size = std::fs::metadata(bin()).unwrap().len();
    eprintln!(
        "perf: binary size = {:.1} MB",
        size as f64 / 1024.0 / 1024.0
    );
    if GATE {
        assert!(
            size < 20 * 1024 * 1024,
            "binary {size} bytes >= 20MB (release profile not stripped?)"
        );
    }

    // Adversarial noise: malformed UTF-8/binary files plus deeply nested
    // directories must not make the indexer/diff path stall or crash.
    let noisy = temp_fixture("noisy");
    let mut deep = noisy.join("backend");
    for i in 0..32 {
        deep = deep.join(format!("d{i:02}"));
    }
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(
        deep.join("deep.ts"),
        "const k = process.env.DEEP_KEY;\nfetch('/api/deep');\n",
    )
    .unwrap();
    let mut malformed_ts = b"fetch('/api/bad');\nconst k = process.env.BAD_KEY;\n".to_vec();
    malformed_ts.extend(std::iter::repeat_n(0xffu8, 128 * 1024));
    std::fs::write(noisy.join("malformed.ts"), &malformed_ts).unwrap();
    let mut binary_sql = vec![0x00u8, 0xff, 0xde, 0xad, 0xbe, 0xef];
    binary_sql.extend(std::iter::repeat_n(b'?', 64 * 1024));
    std::fs::write(noisy.join("malformed.sql"), &binary_sql).unwrap();

    let noisy_cold = timed_verify(&noisy);
    eprintln!("perf: adversarial noise cold index (info only) = {noisy_cold:?}");
    let noisy_warm = min_of((0..3).map(|_| timed_verify(&noisy)));
    eprintln!("perf: adversarial noise warm verify, min of 3 = {noisy_warm:?}");
    if GATE {
        assert!(
            noisy_warm < Duration::from_millis(50),
            "warm verify with malformed/deep files {noisy_warm:?} >= 50ms"
        );
    }

    let _ = std::fs::remove_dir_all(&noisy);
    let _ = std::fs::remove_dir_all(&root);
}

/// Generate a mixed polyglot repo for regression testing
fn generate_mixed_repo(dst: &Path, file_count: usize) {
    std::fs::create_dir_all(dst).unwrap();
    std::fs::create_dir_all(dst.join("src")).unwrap();
    std::fs::create_dir_all(dst.join("routes")).unwrap();
    std::fs::create_dir_all(dst.join("db")).unwrap();
    std::fs::create_dir_all(dst.join("schema")).unwrap();

    // Generate some Rust files
    for i in 0..file_count / 4 {
        let content = format!(
            r#"
pub struct Item{i} {{
    pub id: u64,
    pub name: String,
    pub value: Option<f64>,
}}

pub fn get_item{i}() -> Item{i} {{
    Item{i} {{ id: 1, name: "test".to_string(), value: None }}
}}
"#
        );
        std::fs::write(dst.join("src").join(format!("item_{i}.rs")), content).unwrap();
    }

    // Generate TypeScript files
    for i in 0..file_count / 4 {
        let content = format!(
            r#"
export interface Item{i} {{
    id: number;
    name: string;
    value?: number;
}}

export async function getItem{i}(): Promise<Item{i}> {{
    const res = await fetch(`/api/items/{i}`);
    return res.json();
}}

export async function createItem{i}(data: Partial<Item{i}>): Promise<Item{i}> {{
    const res = await fetch(`/api/items/{i}`, {{
        method: 'POST',
        body: JSON.stringify(data),
    }});
    return res.json();
}}
"#
        );
        std::fs::write(dst.join("routes").join(format!("api_{i}.ts")), content).unwrap();
    }

    // Generate SQL migration files
    for i in 0..file_count / 8 {
        let content = format!(
            r#"
CREATE TABLE items_{i} (
    id SERIAL PRIMARY KEY,
    name TEXT NOT NULL,
    value NUMERIC(10,2) NULL,
    created_at TIMESTAMP DEFAULT NOW()
);

CREATE INDEX idx_items_{i}_name ON items_{i}(name);
"#
        );
        std::fs::write(
            dst.join("db").join(format!("{:03}_create_items.sql", i)),
            content,
        )
        .unwrap();
    }

    // Generate Prisma schema file
    let prisma_content = r#"
datasource db {
  provider = "postgresql"
  url      = env("DATABASE_URL")
}

generator client {
  provider = "prisma-client-js"
}

model Item {
  id        Int      @id @default(autoincrement())
  name      String
  value     Float?
  createdAt DateTime @default(now())
}
"#;
    std::fs::write(dst.join("schema").join("schema.prisma"), prisma_content).unwrap();

    // Generate .env file (placeholder values for testing - not real credentials)
    let env_content = r#"
DATABASE_URL=postgresql://test-user:test-pass@localhost:5432/test-db
API_KEY=test-api-key-12345
"#;
    std::fs::write(dst.join(".env"), env_content).unwrap();
}

#[test]
fn large_repo_perf_regression() {
    // Simulate a 200-file mixed polyglot repo
    let dst = std::env::temp_dir().join(format!("seam-mcp-large-repo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dst);

    generate_mixed_repo(&dst, 200);

    // Index and verify - should complete quickly
    let t = Instant::now();
    let _result = Command::new(bin())
        .args(["verify", "--root"])
        .arg(&dst)
        .output();

    let dt = t.elapsed();
    eprintln!("perf: 200-file repo verify = {dt:?}");

    // Should complete within 500ms for a 200-file repo
    if GATE {
        assert!(
            dt < Duration::from_millis(500),
            "large repo verify {dt:?} >= 500ms"
        );
    }

    // Cleanup
    let _ = std::fs::remove_dir_all(&dst);
}
