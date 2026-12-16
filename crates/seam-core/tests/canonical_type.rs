//! Tests for the cross-language `CanonicalType` normalization, the unified
//! `ContractExtractor` registry, and payload text sanitization.

use seam_core::extract::extractor_for;
use seam_core::index::Lang;
use seam_core::ir::{sanitize_text, CanonicalType};

#[test]
fn rust_nullability_and_containers_normalize() {
    assert_eq!(
        CanonicalType::from_rust("Option<String>"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_rust("Option<Option<u64>>"),
        CanonicalType::Number
    );
    assert_eq!(
        CanonicalType::from_rust("Vec<String>"),
        CanonicalType::Array
    );
    assert_eq!(CanonicalType::from_rust("[i32; 4]"), CanonicalType::Array);
    assert_eq!(
        CanonicalType::from_rust("HashSet<String>"),
        CanonicalType::Array
    );
    assert_eq!(
        CanonicalType::from_rust("HashMap<String, i32>"),
        CanonicalType::Object
    );
    assert_eq!(
        CanonicalType::from_rust("BTreeMap<String, String>"),
        CanonicalType::Object
    );
    assert_eq!(CanonicalType::from_rust("&str"), CanonicalType::String);
    assert_eq!(CanonicalType::from_rust("bool"), CanonicalType::Boolean);
    assert_eq!(CanonicalType::from_rust("f64"), CanonicalType::Number);
    assert_eq!(CanonicalType::from_rust("()"), CanonicalType::Null);
    assert_eq!(
        CanonicalType::from_rust("SomeWeirdType"),
        CanonicalType::Unknown
    );
}

#[test]
fn ts_unions_arrays_and_null_normalize() {
    assert_eq!(
        CanonicalType::from_ts("string | null"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_ts("number | undefined"),
        CanonicalType::Number
    );
    assert_eq!(
        CanonicalType::from_ts("string | null | undefined"),
        CanonicalType::String
    );
    assert_eq!(CanonicalType::from_ts("string[]"), CanonicalType::Array);
    assert_eq!(CanonicalType::from_ts("Array<Date>"), CanonicalType::Array);
    assert_eq!(
        CanonicalType::from_ts("Record<string, number>"),
        CanonicalType::Object
    );
    assert_eq!(CanonicalType::from_ts("boolean"), CanonicalType::Boolean);
    assert_eq!(CanonicalType::from_ts("null"), CanonicalType::Null);
    assert_eq!(CanonicalType::from_ts("void"), CanonicalType::Null);
    assert_eq!(CanonicalType::from_ts("any"), CanonicalType::Unknown);
}

#[test]
fn python_go_sql_nullability_normalize() {
    assert_eq!(
        CanonicalType::from_python("Optional[int]"),
        CanonicalType::Number
    );
    assert_eq!(
        CanonicalType::from_python("str | None"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_python("list[str]"),
        CanonicalType::Array
    );
    assert_eq!(CanonicalType::from_python("dict"), CanonicalType::Object);
    assert_eq!(CanonicalType::from_python("None"), CanonicalType::Null);
    assert_eq!(CanonicalType::from_python("float"), CanonicalType::Number);

    assert_eq!(CanonicalType::from_go("*int"), CanonicalType::Number);
    assert_eq!(CanonicalType::from_go("[]string"), CanonicalType::Array);
    assert_eq!(
        CanonicalType::from_go("map[string]any"),
        CanonicalType::Object
    );
    assert_eq!(CanonicalType::from_go("nil"), CanonicalType::Null);
    assert_eq!(CanonicalType::from_go("string"), CanonicalType::String);

    assert_eq!(CanonicalType::from_sql("NULL"), CanonicalType::Null);
    assert_eq!(
        CanonicalType::from_sql("VARCHAR(255)"),
        CanonicalType::String
    );
    assert_eq!(CanonicalType::from_sql("TEXT"), CanonicalType::String);
    assert_eq!(CanonicalType::from_sql("INTEGER"), CanonicalType::Number);
    assert_eq!(
        CanonicalType::from_sql("NUMERIC(10,2)"),
        CanonicalType::Number
    );
    assert_eq!(CanonicalType::from_sql("BOOLEAN"), CanonicalType::Boolean);
    assert_eq!(CanonicalType::from_sql("JSONB"), CanonicalType::Object);
    assert_eq!(CanonicalType::from_sql("TEXT[]"), CanonicalType::Array);
}

#[test]
fn from_lang_dispatches_by_language_name() {
    assert_eq!(
        CanonicalType::from_lang("rust", "Option<bool>"),
        CanonicalType::Boolean
    );
    assert_eq!(
        CanonicalType::from_lang("python", "Optional[str]"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_lang("go", "*int"),
        CanonicalType::Number
    );
    assert_eq!(CanonicalType::from_lang("sql", "NULL"), CanonicalType::Null);
    assert_eq!(
        CanonicalType::from_lang("prisma", "String?"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_lang("ts", "number | undefined"),
        CanonicalType::Number
    );
    assert_eq!(
        CanonicalType::from_lang("js", "string | null"),
        CanonicalType::String
    );
}

#[test]
fn every_lang_has_a_registered_extractor() {
    for lang in [
        Lang::Rust,
        Lang::Ts,
        Lang::Js,
        Lang::Sql,
        Lang::Env,
        Lang::Yaml,
        Lang::Python,
        Lang::Go,
        Lang::Prisma,
    ] {
        let ext = extractor_for(lang);
        assert!(
            ext.is_some(),
            "no extractor registered for {}",
            lang.as_str()
        );
        assert_eq!(
            ext.map(|e| e.lang()),
            Some(lang),
            "extractor lang mismatch for {}",
            lang.as_str()
        );
    }
}

#[test]
fn sanitize_strips_control_chars_and_bounds_length() {
    assert_eq!(sanitize_text("ab\u{0}c\u{7}d\ne\tf", 256), "abcd\ne\tf");
    let long = "x".repeat(1000);
    let out = sanitize_text(&long, 64);
    assert_eq!(out.len(), 64);
    // truncation must respect char boundaries (multi-byte chars)
    let multi = "é".repeat(100);
    let out = sanitize_text(&multi, 64);
    assert!(out.len() <= 64 && out.chars().all(|c| c == 'é'));
}

#[test]
fn sql_and_prisma_column_types_normalize_for_drift_checks() {
    // DDL definitions carry constraints/defaults after the type; only the
    // leading type token should decide the canonical type.
    assert_eq!(
        CanonicalType::from_sql("INTEGER NOT NULL"),
        CanonicalType::Number
    );
    assert_eq!(
        CanonicalType::from_sql("TEXT NOT NULL"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_sql("TIMESTAMPTZ DEFAULT now()"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_sql("NUMERIC(10,2)"),
        CanonicalType::Number
    );
    assert_eq!(CanonicalType::from_sql("JSONB"), CanonicalType::Object);
    assert_eq!(CanonicalType::from_sql("TEXT[]"), CanonicalType::Array);
    assert_eq!(CanonicalType::from_sql("BOOLEAN"), CanonicalType::Boolean);
    assert_eq!(
        CanonicalType::from_sql("UNKNOWN_ENUM"),
        CanonicalType::Unknown
    );

    // Prisma uses its own spellings for the same wire primitives.
    assert_eq!(
        CanonicalType::from_lang("prisma", "String?"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_lang("prisma", "Int"),
        CanonicalType::Number
    );
    assert_eq!(
        CanonicalType::from_lang("prisma", "DateTime"),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_lang("prisma", "Boolean"),
        CanonicalType::Boolean
    );
    assert_eq!(
        CanonicalType::from_lang("prisma", "Json"),
        CanonicalType::Object
    );
    assert_eq!(
        CanonicalType::from_lang("prisma", "Bytes"),
        CanonicalType::String
    );
}

#[test]
fn cross_language_primitive_matrix_agrees() {
    // A scalar that matches on the wire must normalize to the same variant in
    // every extractor language; otherwise drift checks emit false positives.
    let matching: &[(&str, &str, &str, &str, &str, CanonicalType)] = &[
        (
            "String",
            "string",
            "str",
            "string",
            "TEXT",
            CanonicalType::String,
        ),
        (
            "Option<u64>",
            "number | null",
            "Optional[int]",
            "*int64",
            "INTEGER",
            CanonicalType::Number,
        ),
        (
            "bool",
            "boolean",
            "bool",
            "bool",
            "BOOLEAN",
            CanonicalType::Boolean,
        ),
        (
            "Vec<String>",
            "ReadonlyArray<string>",
            "list[str]",
            "[]string",
            "TEXT[]",
            CanonicalType::Array,
        ),
        (
            "HashMap<String, i32>",
            "Record<string, number>",
            "dict[str, int]",
            "map[string]any",
            "JSONB",
            CanonicalType::Object,
        ),
    ];
    for (rust, ts, python, go, sql, expected) in matching {
        assert_eq!(CanonicalType::from_rust(rust), *expected, "rust {rust}");
        assert_eq!(CanonicalType::from_ts(ts), *expected, "ts {ts}");
        assert_eq!(
            CanonicalType::from_python(python),
            *expected,
            "python {python}"
        );
        assert_eq!(CanonicalType::from_go(go), *expected, "go {go}");
        assert_eq!(CanonicalType::from_sql(sql), *expected, "sql {sql}");
    }
}

#[test]
fn sql_alter_table_drop_column_drift_detection() {
    use seam_core::diff;
    use seam_core::extract::extract_file;
    use seam_core::ir::{ContractNode, MismatchKind, NodeKind, Severity};

    // Test DROP COLUMN detection: when a column is dropped from the schema,
    // but code still references it, we should detect SCHEMA_COLUMN_DRIFT
    let mut nodes = Vec::new();

    // Migration: CREATE TABLE with column 'old_field'
    nodes.extend(extract_file(
        "migrations/001_init.sql",
        "CREATE TABLE items (\n  id INTEGER PRIMARY KEY,\n  old_field TEXT\n);",
    ));

    // Migration: DROP COLUMN old_field
    nodes.extend(extract_file(
        "migrations/002_drop.sql",
        "ALTER TABLE items DROP COLUMN old_field;",
    ));

    // Code that still references the dropped column
    nodes.push(ContractNode::new(
        NodeKind::SqlRef,
        "rs",
        "backend/src/items.rs",
        1,
        "items.old_field".to_string(),
        "items".to_string(),
        "old_field".to_string(),
    ));

    let mm = diff::verify(&nodes);

    // There should be drift detected because code reads old_field but it was dropped
    let drift: Vec<_> = mm
        .iter()
        .filter(|m| {
            m.kind == MismatchKind::SchemaColumnDrift && m.message.contains("items.old_field")
        })
        .collect();
    assert!(
        !drift.is_empty(),
        "Expected SCHEMA_COLUMN_DRIFT for dropped column; got: {mm:?}"
    );

    // The drift should be an error, not a warning
    for m in &drift {
        assert_eq!(
            m.severity,
            Severity::Error,
            "Dropped column drift should be ERROR; got: {m:?}"
        );
    }
}

#[test]
fn openapi_details_normalize_to_canonical_types() {
    use seam_core::extract::extract_file;
    use seam_core::ir::NodeKind;

    let spec = r##"
{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "Address": {
        "type": "object",
        "properties": { "city": { "type": "string" } }
      },
      "User": {
        "type": "object",
        "required": ["id", "uuid", "createdAt"],
        "properties": {
          "id": { "type": "integer", "format": "int64" },
          "uuid": { "type": "string", "format": "uuid" },
          "createdAt": { "type": "string", "format": "date-time" },
          "nickname": { "type": "string" },
          "address": { "$ref": "#/components/schemas/Address" },
          "tags": { "type": "array", "items": { "type": "string" } },
          "metadata": { "type": "object", "properties": { "source": { "type": "string" } } },
          "active": { "type": "boolean" }
        }
      }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", spec);
    let detail = |name: &str| -> &str {
        &nodes
            .iter()
            .find(|n| n.kind == NodeKind::JsonField && n.name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .detail
    };

    let canonical = |name: &str| CanonicalType::from_lang("openapi", detail(name));
    assert_eq!(canonical("User.id"), CanonicalType::Number);
    assert_eq!(canonical("User.uuid"), CanonicalType::String);
    assert_eq!(canonical("User.createdAt"), CanonicalType::String);
    assert_eq!(canonical("User.nickname"), CanonicalType::String); // optional -> " | null"
    assert_eq!(canonical("User.active"), CanonicalType::Boolean);
    assert_eq!(canonical("User.tags"), CanonicalType::Array);
    assert_eq!(canonical("User.metadata"), CanonicalType::Object);
    // A `$ref` to another schema stays a named type (cross-schema reference),
    // which the canonicalizer deliberately reports as Unknown.
    assert_eq!(canonical("User.address"), CanonicalType::Unknown);
}

#[test]
fn proto_details_normalize_to_canonical_types() {
    use seam_core::extract::extract_file;
    use seam_core::ir::NodeKind;

    let src = r#"
syntax = "proto3";
message Order {
  string id = 1;
  int64 total_cents = 2;
  bool paid = 3;
  google.protobuf.Timestamp created_at = 4;
  map<string, string> metadata = 5;
  repeated string tags = 6;
  Address shipping_address = 7;
  repeated Line lines = 8;
}
"#;
    let nodes = extract_file("orders.proto", src);
    let detail = |name: &str| -> &str {
        &nodes
            .iter()
            .find(|n| n.kind == NodeKind::JsonField && n.name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .detail
    };
    let canonical = |name: &str| CanonicalType::from_lang("proto", detail(name));
    assert_eq!(canonical("Order.id"), CanonicalType::String);
    assert_eq!(canonical("Order.total_cents"), CanonicalType::Number);
    assert_eq!(canonical("Order.paid"), CanonicalType::Boolean);
    assert_eq!(canonical("Order.created_at"), CanonicalType::String);
    assert_eq!(canonical("Order.metadata"), CanonicalType::Object);
    assert_eq!(canonical("Order.tags"), CanonicalType::Array);
    assert_eq!(canonical("Order.lines"), CanonicalType::Array);
    assert_eq!(canonical("Order.shipping_address"), CanonicalType::Unknown);
}

#[test]
fn graphql_details_normalize_to_canonical_types() {
    use seam_core::extract::extract_file;
    use seam_core::ir::NodeKind;

    let schema = r#"
type User {
  id: ID!
  name: String
  age: Int
  score: Float!
  active: Boolean!
  tags: [String!]!
  address: Address
}
"#;
    let nodes = extract_file("schema.graphql", schema);
    let detail = |name: &str| -> &str {
        &nodes
            .iter()
            .find(|n| n.kind == NodeKind::JsonField && n.name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .detail
    };

    let canonical = |name: &str| CanonicalType::from_lang("graphql", detail(name));
    assert_eq!(canonical("User.id"), CanonicalType::String);
    assert_eq!(canonical("User.name"), CanonicalType::String);
    assert_eq!(canonical("User.age"), CanonicalType::Number);
    assert_eq!(canonical("User.score"), CanonicalType::Number);
    assert_eq!(canonical("User.active"), CanonicalType::Boolean);
    assert_eq!(canonical("User.tags"), CanonicalType::Array);
    assert_eq!(canonical("User.address"), CanonicalType::Unknown);
}

#[test]
fn go_extractor_details_normalize_with_from_go() {
    use seam_core::extract::extract_file;
    use seam_core::ir::NodeKind;

    let src = r#"
package models

import (
    "database/sql"
    "encoding/json"
    "github.com/google/uuid"
    "github.com/jackc/pgx/v5/pgtype"
)

type Row struct {
    ID       uuid.UUID      `json:"id"`
    Name     string         `json:"name"`
    Nick     sql.NullString `json:"nick"`
    Count    pgtype.Int4    `json:"count"`
    Active   *bool          `json:"active"`
    Meta     json.RawMessage `json:"meta"`
    Amount   pgtype.Numeric `json:"amount"`
}
"#;
    let nodes = extract_file("models/row.go", src);
    let detail = |name: &str| -> &str {
        &nodes
            .iter()
            .find(|n| n.kind == NodeKind::JsonField && n.name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .detail
    };
    assert_eq!(
        CanonicalType::from_go(detail("Row.id")),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_go(detail("Row.name")),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_go(detail("Row.nick")),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_go(detail("Row.count")),
        CanonicalType::Number
    );
    assert_eq!(
        CanonicalType::from_go(detail("Row.active")),
        CanonicalType::Boolean
    );
    assert_eq!(
        CanonicalType::from_go(detail("Row.meta")),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_go(detail("Row.amount")),
        CanonicalType::Number
    );
}
