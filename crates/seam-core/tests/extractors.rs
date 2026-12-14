//! Unit tests for the per-language extractors on inline snippets.

use seam_core::extract::extract_file;
use seam_core::ir::NodeKind;

#[test]
fn ts_fetch_axios_interface_and_env() {
    let src = r#"
import axios from "axios";
const BASE = process.env.API_BASE_URL;
export interface Order {
  id: number;
  total: number;
}
export async function getOrder(id: number) {
  const res = await fetch(`/api/orders/${id}`);
  return res.json();
}
export async function del(id: number) {
  await axios.delete("/api/orders/" + id);
}
"#;
    let nodes = extract_file("web/api.ts", src);
    let fetches: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::FetchCall)
        .map(|n| n.name.as_str())
        .collect();
    assert!(fetches.contains(&"GET /api/orders/*"), "fetches: {fetches:?}");
    assert!(fetches.contains(&"DELETE /api/orders/*"), "fetches: {fetches:?}");
    assert!(nodes.iter().any(|n| n.kind == NodeKind::JsonField && n.name == "Order.total" && n.detail == "number"));
    assert!(nodes.iter().any(|n| n.kind == NodeKind::EnvRead && n.name == "API_BASE_URL"));
}

#[test]
fn rust_axum_attr_serde_rename_sql_string_env() {
    let src = r#"
use serde::Serialize;

#[derive(Serialize)]
pub struct Order {
    pub id: u64,
    #[serde(rename = "totalAmount")]
    pub total: f64,
}

#[get("/api/orders/{id}")]
async fn get_order() {}

pub fn q() {
    let s = "SELECT id, name FROM users WHERE id = $1";
    let _ = s;
    let _db = std::env::var("DATABASE_URL");
}
"#;
    let nodes = extract_file("src/main.rs", src);
    assert!(nodes.iter().any(|n| n.kind == NodeKind::Route && n.name == "GET /api/orders/*"), "routes: {:?}", nodes.iter().filter(|n| n.kind == NodeKind::Route).map(|n| &n.name).collect::<Vec<_>>());
    assert!(nodes.iter().any(|n| n.kind == NodeKind::JsonField && n.name == "Order.totalAmount" && n.detail == "f64"));
    assert!(nodes.iter().any(|n| n.kind == NodeKind::JsonField && n.name == "Order.id" && n.detail == "u64"));
    assert!(nodes.iter().any(|n| n.kind == NodeKind::SqlRef && n.name == "users.name"));
    assert!(nodes.iter().any(|n| n.kind == NodeKind::EnvRead && n.name == "DATABASE_URL"));
}

#[test]
fn sql_ddl_present_and_dropped() {
    let ddl = "-- create users\nCREATE TABLE users (\n  id INTEGER PRIMARY KEY,\n  name TEXT\n);\nALTER TABLE users DROP COLUMN name;\n";
    let nodes = extract_file("migrations/001.sql", ddl);
    assert!(nodes.iter().any(|n| n.kind == NodeKind::Column && n.name == "users.id" && n.shape == "present"));
    assert!(nodes.iter().any(|n| n.kind == NodeKind::Column && n.name == "users.name" && n.shape == "present"));
    assert!(nodes.iter().any(|n| n.kind == NodeKind::Column && n.name == "users.name" && n.shape == "dropped"));
    // the comment must not leak identifiers (regression: "001.sql" was once parsed as table.column)
    assert!(!nodes.iter().any(|n| n.kind == NodeKind::SqlRef));
}

#[test]
fn env_file_and_compose_environment() {
    let nodes = extract_file(".env.example", "DATABASE_URL=postgres://x\n# comment\nPORT=8080\n");
    assert_eq!(nodes.iter().filter(|n| n.kind == NodeKind::EnvKey).count(), 2);

    let yml = "services:\n  db:\n    image: postgres\n    environment:\n      POSTGRES_USER: shop\n      - LEGACY=1\n";
    let nodes = extract_file("docker-compose.yml", yml);
    let keys: Vec<&str> = nodes.iter().filter(|n| n.kind == NodeKind::EnvKey).map(|n| n.name.as_str()).collect();
    assert!(keys.contains(&"POSTGRES_USER"), "keys: {keys:?}");
    assert!(keys.contains(&"LEGACY"), "keys: {keys:?}");
}

#[test]
fn diff_route_matching_with_path_params() {
    use seam_core::ir::{normalize_route_path, route_path_matches};
    let p = normalize_route_path("/api/orders/{id}");
    let c = normalize_route_path("/api/orders/42");
    assert!(route_path_matches(&p, &c));
    let c2 = normalize_route_path("/api/orders/42/items");
    assert!(!route_path_matches(&p, &c2));
}
