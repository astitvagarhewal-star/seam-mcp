# Overnight Queue

## Completed
- [x] Add edge-case test for nullable TypeScript union fields in crates/seam-core/tests/extractors.rs (ts_nullable_union_fields_handled_gracefully)
- [x] Add SQL ALTER TABLE DROP COLUMN drift test in crates/seam-core/tests/canonical_type.rs (sql_alter_table_drop_column_drift_detection)
- [x] Run cargo clippy --workspace --all-targets and fix remaining warnings
- [x] Add stale entry purge in db.rs (purge_stale_entries method)
- [x] Add TypeScript Pick/Omit/Partial extraction test
- [x] Add TypeScript optional fields and RENAME COLUMN tests

## Security Fixes
- [x] CRITICAL: Add path traversal protection to purge_stale_entries - validates paths stay within workspace root before removal
- [x] HIGH: Add debug logging for constraint keyword column filtering in SQL extractor - makes skipped columns visible in logs

## Remaining / Notes
- [ ] Fix false positive on missing packages/shared/ in crates/seam-mcp/tests/
  - Note: All unit tests pass including shared_type_validation_three_way. This may be a concern for real project verify runs, not unit tests. The shared type mechanism correctly tracks type relationships across backend/frontend.