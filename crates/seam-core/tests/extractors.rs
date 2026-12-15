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
    assert!(
        fetches.contains(&"GET /api/orders/*"),
        "fetches: {fetches:?}"
    );
    assert!(
        fetches.contains(&"DELETE /api/orders/*"),
        "fetches: {fetches:?}"
    );
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "Order.total" && n.detail == "number"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::EnvRead && n.name == "API_BASE_URL"));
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
    assert!(
        nodes
            .iter()
            .any(|n| n.kind == NodeKind::Route && n.name == "GET /api/orders/*"),
        "routes: {:?}",
        nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Route)
            .map(|n| &n.name)
            .collect::<Vec<_>>()
    );
    assert!(nodes.iter().any(|n| n.kind == NodeKind::JsonField
        && n.name == "Order.totalAmount"
        && n.detail == "f64"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "Order.id" && n.detail == "u64"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::SqlRef && n.name == "users.name"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::EnvRead && n.name == "DATABASE_URL"));
}

#[test]
fn sql_ddl_present_and_dropped() {
    let ddl = "-- create users\nCREATE TABLE users (\n  id INTEGER PRIMARY KEY,\n  name TEXT\n);\nALTER TABLE users DROP COLUMN name;\n";
    let nodes = extract_file("migrations/001.sql", ddl);
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::Column && n.name == "users.id" && n.shape == "present"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::Column && n.name == "users.name" && n.shape == "present"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::Column && n.name == "users.name" && n.shape == "dropped"));
    // the comment must not leak identifiers (regression: "001.sql" was once parsed as table.column)
    assert!(!nodes.iter().any(|n| n.kind == NodeKind::SqlRef));
}

#[test]
fn env_file_and_compose_environment() {
    let nodes = extract_file(
        ".env.example",
        "DATABASE_URL=postgres://x\n# comment\nPORT=8080\n",
    );
    assert_eq!(
        nodes.iter().filter(|n| n.kind == NodeKind::EnvKey).count(),
        2
    );

    let yml = "services:\n  db:\n    image: postgres\n    environment:\n      POSTGRES_USER: shop\n      - LEGACY=1\n";
    let nodes = extract_file("docker-compose.yml", yml);
    let keys: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvKey)
        .map(|n| n.name.as_str())
        .collect();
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
    // Flask-style <id> params normalize to a wildcard too
    let f = normalize_route_path("/api/orders/<id>");
    assert!(route_path_matches(
        &f,
        &normalize_route_path("/api/orders/42")
    ));
}

#[test]
fn ts_axios_alias_react_query_express_drizzle() {
    let src = r#"
import axios from "axios";
import express from "express";
import { pgTable, integer, text } from "drizzle-orm/pg-core";
const api = axios.create({ baseURL: "/api" });
const app = express();
app.get("/api/orders/:id", handler);
app.delete("/api/orders/:id", handler);
export const users = pgTable("users", {
  id: integer("id").primaryKey(),
  email: text("email_address"),
});
export function useOrders() {
  return useQuery({ queryKey: ["/api/orders"] });
}
export async function load(id: number) {
  await api.get(`/api/orders/${id}`);
  await api.post("/api/orders", {});
}
"#;
    let nodes = extract_file("web/api.ts", src);
    let fetches: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::FetchCall)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        fetches.contains(&"GET /api/orders/*"),
        "fetches: {fetches:?}"
    );
    assert!(
        fetches.contains(&"POST /api/orders"),
        "fetches: {fetches:?}"
    );
    assert!(
        fetches.contains(&"GET /api/orders"),
        "react-query path: {fetches:?}"
    );
    let routes: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Route)
        .map(|n| n.name.as_str())
        .collect();
    assert!(routes.contains(&"GET /api/orders/*"), "routes: {routes:?}");
    assert!(
        routes.contains(&"DELETE /api/orders/*"),
        "routes: {routes:?}"
    );
    let cols: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        cols.contains(&"users.id") && cols.contains(&"users.email_address"),
        "cols: {cols:?}"
    );
}

#[test]
fn rust_sqlx_query_macros() {
    let src = r##"
fn q() {
    let _ = sqlx::query!("SELECT id, email FROM users WHERE id = $1");
    let _ = sqlx::query_scalar!(r#"SELECT id FROM orders"#);
    let _ = query!("UPDATE users SET name = $1");
}
"##;
    let nodes = extract_file("src/db.rs", src);
    let refs: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::SqlRef)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        refs.contains(&"users.id") && refs.contains(&"users.email"),
        "refs: {refs:?}"
    );
    assert!(refs.contains(&"orders.id"), "refs: {refs:?}");
    assert!(refs.contains(&"users.name"), "refs: {refs:?}");
}

#[test]
fn prisma_schema_columns() {
    let schema = r#"
model User {
  id    Int     @id
  email String  @map("email_address")
  name  String?
  @@map("users")
}
"#;
    let nodes = extract_file("prisma/schema.prisma", schema);
    let cols: Vec<(&str, &str)> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .map(|n| (n.name.as_str(), n.shape.as_str()))
        .collect();
    assert!(cols.contains(&("users.id", "present")), "cols: {cols:?}");
    assert!(
        cols.contains(&("users.email_address", "present")),
        "cols: {cols:?}"
    );
    assert!(cols.contains(&("users.name", "present")), "cols: {cols:?}");
}

#[test]
fn python_fastapi_flask_pydantic_env_sql() {
    let src = r#"
from fastapi import FastAPI
import os
app = FastAPI()

@app.get("/api/orders/{id}")
async def get_order(id: int): ...

@app.route("/api/orders", methods=["POST"])
def create_order(): ...

from pydantic import BaseModel
class Order(BaseModel):
    id: int
    total_amount: float

def cfg():
    return os.getenv("DATABASE_URL") + os.environ["API_KEY"]

def q():
    cur.execute("SELECT id, name FROM users WHERE id = %s")
"#;
    let nodes = extract_file("app/main.py", src);
    let routes: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Route)
        .map(|n| n.name.as_str())
        .collect();
    assert!(routes.contains(&"GET /api/orders/*"), "routes: {routes:?}");
    assert!(routes.contains(&"POST /api/orders"), "routes: {routes:?}");
    let fields: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        fields.contains(&"Order.id") && fields.contains(&"Order.total_amount"),
        "fields: {fields:?}"
    );
    let envs: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvRead)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        envs.contains(&"DATABASE_URL") && envs.contains(&"API_KEY"),
        "envs: {envs:?}"
    );
    let refs: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::SqlRef)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        refs.contains(&"users.id") && refs.contains(&"users.name"),
        "refs: {refs:?}"
    );
}

#[test]
fn go_routes_struct_tags_env_sql() {
    let src = r#"
package main

import (
    "net/http"
    "os"
)

type Order struct {
    ID    int     `json:"id"`
    Total float64 `json:"total_amount"`
}

func main() {
    http.HandleFunc("/api/orders", listOrders)
    r.GET("/api/orders/:id", getOrder)
    key := os.Getenv("API_KEY")
    rows, _ := db.Query("SELECT id, name FROM users")
    _, _, _ = key, rows, http.MethodGet
}
"#;
    let nodes = extract_file("main.go", src);
    let routes: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Route)
        .map(|n| n.name.as_str())
        .collect();
    assert!(routes.contains(&"GET /api/orders"), "routes: {routes:?}");
    assert!(routes.contains(&"GET /api/orders/*"), "routes: {routes:?}");
    let fields: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        fields.contains(&"Order.id") && fields.contains(&"Order.total_amount"),
        "fields: {fields:?}"
    );
    let envs: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvRead)
        .map(|n| n.name.as_str())
        .collect();
    assert!(envs.contains(&"API_KEY"), "envs: {envs:?}");
    let refs: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::SqlRef)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        refs.contains(&"users.id") && refs.contains(&"users.name"),
        "refs: {refs:?}"
    );
}

#[test]
fn cross_language_field_drift_python_vs_ts() {
    use seam_core::diff;
    use seam_core::ir::{ContractNode, MismatchKind, NodeKind};
    let node = |lang: &str, name: &str, shape: &str, detail: &str| {
        ContractNode::new(
            NodeKind::JsonField,
            lang,
            "f",
            1,
            name.to_string(),
            shape.to_string(),
            detail.to_string(),
        )
    };
    let nodes = vec![
        node("python", "Order", "class", ""),
        node("python", "Order.id", "Order", "int"),
        node("ts", "Order", "interface", ""),
        node("ts", "Order.total", "Order", "number"), // no such field in the pydantic model
        node("ts", "Order.id", "Order", "string"),    // int vs string -> TYPE_MISMATCH
    ];
    let mm = diff::verify(&nodes);
    assert!(
        mm.iter()
            .any(|m| m.kind == MismatchKind::FieldRemoved && m.message.contains("Order.total")),
        "mm: {mm:?}"
    );
    assert!(
        mm.iter()
            .any(|m| m.kind == MismatchKind::TypeMismatch && m.message.contains("Order.id")),
        "mm: {mm:?}"
    );
}
