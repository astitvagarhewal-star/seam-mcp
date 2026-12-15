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
