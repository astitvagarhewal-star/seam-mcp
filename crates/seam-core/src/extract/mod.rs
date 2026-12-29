//! Per-language extractors: turn file text into normalized `ContractNode`s.
//!
//! Every language implements the unified [`ContractExtractor`] trait and is
//! registered in the single dispatch table [`extractor_for`], so extraction
//! follows one consistent interface. Adding a language = one impl + one match
//! arm + tests in `crates/seam-core/tests/extractors.rs`.
//!
//! Format-only extractors (GraphQL SDL, OpenAPI/Swagger documents, Protobuf
//! schemas, JSON Schema, Avro `.avsc`) are not tied to a [`Lang`] variant
//! because their file extensions (`.graphql`, `.gql`, `openapi.json`,
//! `swagger.yaml`, `.proto`, `.schema.json`, `.avsc`) are not part of the
//! language enum. They are dispatched by path/content before the language
//! table, which keeps `index.rs` untouched.

pub mod env;
pub mod go;
pub mod graphql;
pub mod json_schema;
pub mod kotlin;
pub mod openapi;
pub mod prisma;
pub mod proto;
pub mod python;
pub mod rust;
pub mod sql;
pub mod swift;
pub mod ts;
pub(crate) mod util;

use crate::index::{lang_for, Lang};
use crate::ir::ContractNode;
use std::path::Path;

/// Unified extraction interface implemented by all language extractors.
pub trait ContractExtractor {
    /// Which language this extractor handles.
    fn lang(&self) -> Lang;
    /// Append every contract node found in `text` of repo-relative `file` to `out`.
    fn extract(&self, file: &str, text: &str, out: &mut Vec<ContractNode>);
}

/// Single dispatch table: language → extractor.
pub fn extractor_for(lang: Lang) -> Option<&'static dyn ContractExtractor> {
    static TS: ts::TsExtractor = ts::TsExtractor(Lang::Ts);
    static JS: ts::TsExtractor = ts::TsExtractor(Lang::Js);
    static RUST: rust::RustExtractor = rust::RustExtractor;
    static SQL: sql::SqlExtractor = sql::SqlExtractor;
    static ENV: env::EnvExtractor = env::EnvExtractor(Lang::Env);
    static YAML: env::EnvExtractor = env::EnvExtractor(Lang::Yaml);
    static PYTHON: python::PythonExtractor = python::PythonExtractor;
    static GO: go::GoExtractor = go::GoExtractor;
    static PRISMA: prisma::PrismaExtractor = prisma::PrismaExtractor;
    static KOTLIN: kotlin::KotlinExtractor = kotlin::KotlinExtractor;
    static SWIFT: swift::SwiftExtractor = swift::SwiftExtractor;
    match lang {
        Lang::Ts => Some(&TS),
        Lang::Js => Some(&JS),
        Lang::Rust => Some(&RUST),
        Lang::Sql => Some(&SQL),
        Lang::Env => Some(&ENV),
        Lang::Yaml => Some(&YAML),
        Lang::Python => Some(&PYTHON),
        Lang::Go => Some(&GO),
        Lang::Prisma => Some(&PRISMA),
        Lang::Kotlin => Some(&KOTLIN),
        Lang::Swift => Some(&SWIFT),
    }
}

/// Extract all contract nodes from one file's text. `rel` is the repo-relative path.
pub fn extract_file(rel: &str, text: &str) -> Vec<ContractNode> {
    let mut out = Vec::new();
    // Format-only extractors run before the language table: their extensions
    // are not represented in `Lang`, and OpenAPI YAML must not be mistaken for
    // a docker-compose file by the env extractor.
    if graphql::handles(rel) {
        graphql::extract(rel, text, &mut out);
        return out;
    }
    if proto::handles(rel) {
        proto::extract(rel, text, &mut out);
        return out;
    }
    if openapi::handles(rel, text) {
        openapi::extract(rel, text, &mut out);
        return out;
    }
    if json_schema::handles(rel, text) {
        json_schema::extract(rel, text, &mut out);
        return out;
    }
    if let Some(lang) = lang_for(Path::new(rel)) {
        if let Some(ex) = extractor_for(lang) {
            ex.extract(rel, text, &mut out);
        }
    }
    out
}
