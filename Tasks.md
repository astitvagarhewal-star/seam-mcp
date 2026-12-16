# Overnight Queue
- [ ] Fix false positive on missing packages/shared/ in crates/seam-mcp/tests/
  - Note: All tests pass including shared_type_validation_three_way. This may be a concern for real project verify runs, not unit tests.
- [x] Add edge-case test for nullable TypeScript union fields in crates/seam-core/tests/extractors.rs (ts_nullable_union_fields_handled_gracefully)
- [x] Add SQL ALTER TABLE DROP COLUMN drift test in crates/seam-core/tests/canonical_type.rs (sql_alter_table_drop_column_drift_detection)
- [x] Run cargo clippy --workspace --all-targets and fix remaining warnings