# Contributing to seam-mcp

Thanks for helping make cross-boundary drift detection boring and reliable.
Issues and PRs are welcome — see [SECURITY.md](SECURITY.md) for how to report
vulnerabilities privately.

## Build & test

Requires a recent stable Rust toolchain (2021 edition, cargo ≥ 1.85).

```bash
cargo build --workspace          # debug build
cargo test --workspace           # unit + integration tests (debug)
cargo test --release --workspace # includes tests/perf_gate.rs, which only
                                 # asserts in release mode
cargo fmt --all                  # format (CI enforces --check)
cargo clippy --workspace --all-targets -- -D warnings   # lint (CI enforces)
```

The performance gate (`crates/seam-mcp/tests/perf_gate.rs`, release only)
enforces: warm `verify` < 30ms, cold start < 15ms, hook < 15ms, RSS < 25MB,
release binary < 20MB. If you touch the indexing or diff path, run the release
tests before opening a PR.

## Project layout

```
crates/seam-core/    library: IR, extractors, SQLite index, diff engine
  src/ir.rs          ContractNode / Mismatch / CanonicalType (canonical wire types)
  src/extract/       one ContractExtractor per language (ts, rust, sql, python, go, prisma, env/yaml)
  src/db.rs          SQLite store (.seam/seam.db), WAL, mtime+hash incremental indexing
  src/index.rs       gitignore-aware walker + workspace path sandboxing
  src/diff.rs        verify / trace / dead_contracts / seam_map
  src/error.rs       SeamError (thiserror) — no unwrap/expect/panic in library code
crates/seam-mcp/     binary: MCP stdio server (`serve`), PostToolUse hook, `verify` CLI
```

## Adding a new tree-sitter extractor

1. Add the grammar crate to `crates/seam-core/Cargo.toml` (e.g.
   `tree-sitter-xyz = "0.x"`) and to the workspace `Cargo.toml` if shared.
2. Create `crates/seam-core/src/extract/xyz.rs` implementing
   `ContractExtractor` (`fn lang(&self) -> Lang`, `fn extract(&self, file, text, out)`).
   Use the helpers in `extract/util.rs` (`parse`, `run_query`, `text_of`,
   `line_of`) and `lazy_re::LazyRe` for regexes — **never** `unwrap()`/`expect()`
   in library code; degrade with a `tracing::warn!` instead.
3. Register it in `extract/mod.rs`: add a `Lang` variant in `index.rs`
   (+ extension mapping in `lang_for`), and wire it into `extractor_for`.
4. Add tests to `crates/seam-core/tests/extractors.rs` (inline snippets) and,
   if it participates in cross-language checks, to the diff tests.
5. Run `cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.

New node fields must be built through `ContractNode::new`, which sanitizes and
length-bounds every string — never construct nodes by hand.

## Commit & PR conventions

- Conventional commits: `feat:`, `fix:`, `refactor:`, `docs:`, `test:`, `perf:`, `chore:`.
- Keep PRs focused; include a test plan. CI runs fmt/clippy/tests on
  ubuntu-latest and macos-latest (see `.github/workflows/ci.yml`).
- Releases are cut from `v*` tags by `.github/workflows/release.yml`.
