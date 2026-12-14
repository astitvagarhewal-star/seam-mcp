//! Per-language extractors: turn file text into normalized `ContractNode`s.

pub mod env;
pub mod go;
pub mod prisma;
pub mod python;
pub mod rust;
pub mod sql;
pub mod ts;

use crate::index::{lang_for, Lang};
use crate::ir::ContractNode;
use std::path::Path;

/// Extract all contract nodes from one file's text. `rel` is the repo-relative path.
pub fn extract_file(rel: &str, text: &str) -> Vec<ContractNode> {
    let mut out = Vec::new();
    match lang_for(Path::new(rel)) {
        Some(Lang::Rust) => rust::extract(rel, text, &mut out),
        Some(Lang::Ts) => ts::extract(rel, text, Lang::Ts, &mut out),
        Some(Lang::Js) => ts::extract(rel, text, Lang::Js, &mut out),
        Some(Lang::Sql) => sql::extract_sql_file(rel, text, &mut out),
        Some(Lang::Env) => env::extract_env_file(rel, text, &mut out),
        Some(Lang::Yaml) => env::extract_yaml_file(rel, text, &mut out),
        Some(Lang::Python) => python::extract(rel, text, &mut out),
        Some(Lang::Go) => go::extract(rel, text, &mut out),
        Some(Lang::Prisma) => prisma::extract(rel, text, &mut out),
        None => {}
    }
    out
}
