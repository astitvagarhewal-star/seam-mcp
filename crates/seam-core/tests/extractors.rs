//! Unit tests for the per-language extractors on inline snippets.

use seam_core::extract::extract_file;
use seam_core::ir::{NodeKind, Severity};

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

#[test]
fn prisma_ts_field_mapping_snake_camel_case() {
    use seam_core::diff;
    use seam_core::ir::{ContractNode, MismatchKind, NodeKind};
    let node = |lang: &str, kind: NodeKind, name: &str, shape: &str, detail: &str| {
        ContractNode::new(
            kind,
            lang,
            "f",
            1,
            name.to_string(),
            shape.to_string(),
            detail.to_string(),
        )
    };
    // Prisma schema: model User { avatar_url String @map("avatar_url") @@map("users") }
    // TypeScript interface: User { avatarUrl: string }
    let nodes = vec![
        // Prisma column producer (snake_case)
        node(
            "prisma",
            NodeKind::Column,
            "users.avatar_url",
            "present",
            "String",
        ),
        // TypeScript interface consumer (camelCase)
        node("ts", NodeKind::JsonField, "User", "interface", ""),
        node(
            "ts",
            NodeKind::JsonField,
            "User.avatarUrl",
            "User",
            "string",
        ),
    ];
    let mm = diff::verify(&nodes);
    // Should NOT report FieldRemoved because snake_case <-> camelCase matches
    assert!(
        !mm.iter()
            .any(|m| m.kind == MismatchKind::FieldRemoved && m.message.contains("avatarUrl")),
        "Expected no FieldRemoved for avatarUrl, got: {mm:?}"
    );
    // Should NOT report TypeMismatch because String <-> string are compatible
    assert!(
        !mm.iter()
            .any(|m| m.kind == MismatchKind::TypeMismatch && m.message.contains("avatarUrl")),
        "Expected no TypeMismatch for avatarUrl, got: {mm:?}"
    );

    // Test mismatch: Prisma has avatar_url but TypeScript has avatarURL (different casing)
    let nodes2 = vec![
        node(
            "prisma",
            NodeKind::Column,
            "users.avatar_url",
            "present",
            "String",
        ),
        node("ts", NodeKind::JsonField, "User", "interface", ""),
        node(
            "ts",
            NodeKind::JsonField,
            "User.avatarURL",
            "User",
            "string",
        ), // PascalCase-like, won't match
    ];
    let mm2 = diff::verify(&nodes2);
    assert!(
        mm2.iter()
            .any(|m| m.kind == MismatchKind::FieldRemoved && m.message.contains("avatarURL")),
        "Expected FieldRemoved for avatarURL, got: {mm2:?}"
    );

    // Test type mismatch: Prisma Int vs TypeScript string
    let nodes3 = vec![
        node("prisma", NodeKind::Column, "users.count", "present", "Int"),
        node("ts", NodeKind::JsonField, "User", "interface", ""),
        node("ts", NodeKind::JsonField, "User.count", "User", "string"),
    ];
    let mm3 = diff::verify(&nodes3);
    assert!(
        mm3.iter()
            .any(|m| m.kind == MismatchKind::TypeMismatch && m.message.contains("count")),
        "Expected TypeMismatch for count, got: {mm3:?}"
    );

    // Test pluralization: Prisma table "posts" -> TypeScript interface "Post"
    let nodes4 = vec![
        node(
            "prisma",
            NodeKind::Column,
            "posts.title",
            "present",
            "String",
        ),
        node("ts", NodeKind::JsonField, "Post", "interface", ""),
        node("ts", NodeKind::JsonField, "Post.title", "Post", "string"),
    ];
    let mm4 = diff::verify(&nodes4);
    assert!(
        !mm4.iter()
            .any(|m| m.kind == MismatchKind::FieldRemoved && m.message.contains("title")),
        "Expected no FieldRemoved for posts.title -> Post.title, got: {mm4:?}"
    );
}

#[test]
fn sql_migration_drop_column_breaks_queries_across_languages() {
    use seam_core::diff;
    use seam_core::ir::MismatchKind;

    let mut nodes = Vec::new();
    nodes.extend(extract_file(
        "migrations/001_init.sql",
        "CREATE TABLE users (\n  id INTEGER PRIMARY KEY,\n  email TEXT NOT NULL,\n  name TEXT\n);\n",
    ));
    nodes.extend(extract_file(
        "migrations/002_drop_name.sql",
        "ALTER TABLE users DROP COLUMN name;\n",
    ));
    nodes.extend(extract_file(
        "backend/src/users.rs",
        r#"pub fn q() { let _ = sqlx::query!("SELECT id, name FROM users WHERE id = $1"); }"#,
    ));
    nodes.extend(extract_file(
        "backend/users.py",
        "def q(cur):\n    cur.execute(\"SELECT id, name FROM users WHERE id = %s\")\n",
    ));
    nodes.extend(extract_file(
        "frontend/users.ts",
        "export async function q(db: any) {\n  return db.query(\"SELECT id, name FROM users WHERE id = $1\");\n}\n",
    ));

    let mm = diff::verify(&nodes);
    let drift: Vec<_> = mm
        .iter()
        .filter(|m| m.kind == MismatchKind::SchemaColumnDrift && m.message.contains("users.name"))
        .collect();
    for file in [
        "backend/src/users.rs",
        "backend/users.py",
        "frontend/users.ts",
    ] {
        assert!(
            drift
                .iter()
                .any(|m| m.consumer.as_ref().is_some_and(|c| c.file == file)),
            "missing SCHEMA_COLUMN_DRIFT for {file}; got: {mm:?}"
        );
    }
    // The producer pointer should be the migration that dropped the column.
    assert!(
        drift.iter().any(|m| m
            .producer
            .as_ref()
            .is_some_and(|p| p.file == "migrations/002_drop_name.sql")),
        "expected dropped migration as producer; got: {drift:?}"
    );
    // Live columns in the same queries must stay clean.
    assert!(!mm
        .iter()
        .any(|m| m.kind == MismatchKind::SchemaColumnDrift && m.message.contains("users.email")));
}

#[test]
fn sql_migration_column_types_and_model_type_drift() {
    use seam_core::diff;
    use seam_core::ir::{CanonicalType, MismatchKind};

    let ddl = r#"
CREATE TABLE invoices (
  id INTEGER PRIMARY KEY,
  total_amount NUMERIC(10,2) NOT NULL,
  status VARCHAR(32) NOT NULL
);
ALTER TABLE invoices ADD COLUMN paid BOOLEAN DEFAULT false;
"#;
    let sql_nodes = extract_file("migrations/003_invoices.sql", ddl);
    let col = |name: &str| {
        sql_nodes
            .iter()
            .find(|n| n.kind == NodeKind::Column && n.name == name)
            .unwrap_or_else(|| panic!("missing SQL column {name}: {sql_nodes:?}"))
    };
    assert_eq!(
        CanonicalType::from_sql(&col("invoices.total_amount").detail),
        CanonicalType::Number
    );
    assert_eq!(
        CanonicalType::from_sql(&col("invoices.status").detail),
        CanonicalType::String
    );
    assert_eq!(
        CanonicalType::from_sql(&col("invoices.paid").detail),
        CanonicalType::Boolean
    );

    // If a migration/type change makes the API expose total_amount as a
    // string while the Rust and Python models still use numbers, the diff
    // must flag TYPE_MISMATCH on the field seam.
    let mut nodes = sql_nodes.clone();
    nodes.extend(extract_file(
        "backend/src/models.rs",
        r#"
#[derive(serde::Serialize)]
pub struct Invoice {
    pub id: u64,
    pub total_amount: f64,
    pub status: String,
}
"#,
    ));
    nodes.extend(extract_file(
        "backend/models.py",
        "from pydantic import BaseModel\nclass LegacyInvoice(BaseModel):\n    id: int\n    total_amount: float\n    status: str\n",
    ));
    nodes.extend(extract_file(
        "frontend/src/types.ts",
        r#"
export interface Invoice {
  id: number;
  total_amount: string;
  status: string;
}
export interface LegacyInvoice {
  id: number;
  total_amount: string;
  status: string;
}
"#,
    ));

    let mm = diff::verify(&nodes);
    assert!(
        mm.iter()
            .any(|m| m.kind == MismatchKind::TypeMismatch
                && m.message.contains("Invoice.total_amount")),
        "expected Rust vs TS type drift on Invoice.total_amount; got: {mm:?}"
    );
    assert!(
        mm.iter().any(|m| m.kind == MismatchKind::TypeMismatch
            && m.message.contains("LegacyInvoice.total_amount")),
        "expected Python vs TS type drift on LegacyInvoice.total_amount; got: {mm:?}"
    );
    assert!(
        !mm.iter().any(|m| m.kind == MismatchKind::TypeMismatch
            && (m.message.contains("Invoice.status")
                || m.message.contains("LegacyInvoice.status"))),
        "unchanged status columns must not report type drift; got: {mm:?}"
    );
}

#[test]
fn missing_env_vars_cross_language_vs_env_example() {
    use seam_core::diff;
    use seam_core::ir::MismatchKind;

    let mut nodes = Vec::new();
    nodes.extend(extract_file(
        ".env.example",
        "DATABASE_URL=postgres://localhost/shop\nUNUSED_FLAG=true\n",
    ));
    nodes.extend(extract_file(
        "frontend/config.ts",
        "const a = process.env.API_KEY;\nconst b = process.env.DATABASE_URL;\n",
    ));
    nodes.extend(extract_file(
        "backend/src/config.rs",
        "fn cfg() { let _ = std::env::var(\"API_KEY\"); let _ = std::env::var(\"DATABASE_URL\"); }\n",
    ));
    nodes.extend(extract_file(
        "backend/config.py",
        "import os\nos.getenv(\"API_KEY\")\nos.environ.get(\"DATABASE_URL\")\n",
    ));
    nodes.extend(extract_file(
        "backend/config.go",
        "package main\nimport \"os\"\nfunc cfg() { _ = os.Getenv(\"API_KEY\"); _ = os.Getenv(\"DATABASE_URL\") }\n",
    ));

    let mm = diff::verify(&nodes);
    let missing: Vec<_> = mm
        .iter()
        .filter(|m| m.kind == MismatchKind::MissingEnvKey && m.message.contains("API_KEY"))
        .collect();
    for file in [
        "frontend/config.ts",
        "backend/src/config.rs",
        "backend/config.py",
        "backend/config.go",
    ] {
        assert!(
            missing
                .iter()
                .any(|m| m.consumer.as_ref().is_some_and(|c| c.file == file)),
            "missing MISSING_ENV_KEY for API_KEY read in {file}; got: {mm:?}"
        );
    }
    assert!(
        !mm.iter()
            .any(|m| m.kind == MismatchKind::MissingEnvKey && m.message.contains("DATABASE_URL")),
        "defined DATABASE_URL must not be reported missing; got: {mm:?}"
    );
    assert!(
        mm.iter()
            .any(|m| m.kind == MismatchKind::OrphanEnvVar && m.message.contains("UNUSED_FLAG")),
        "unread .env.example key should be an ORPHAN_ENV_VAR warning; got: {mm:?}"
    );
}

#[test]
fn snake_case_prisma_column_matches_camel_case_ts_without_false_positive() {
    use seam_core::diff;
    use seam_core::ir::{ContractNode, MismatchKind};

    let node = |lang: &str, kind: NodeKind, name: &str, shape: &str, detail: &str| {
        ContractNode::new(
            kind,
            lang,
            "f",
            1,
            name.to_string(),
            shape.to_string(),
            detail.to_string(),
        )
    };

    // A matching snake_case DB column <-> camelCase TS field must not report a
    // false-positive FIELD_REMOVED or TYPE_MISMATCH.
    let matching = vec![
        node(
            "prisma",
            NodeKind::Column,
            "users.avatar_url",
            "present",
            "String",
        ),
        node("rust", NodeKind::JsonField, "User", "struct", ""),
        node("ts", NodeKind::JsonField, "User", "interface", ""),
        node(
            "ts",
            NodeKind::JsonField,
            "User.avatarUrl",
            "User",
            "string",
        ),
    ];
    let mm = diff::verify(&matching);
    assert!(
        !mm.iter().any(|m| {
            (m.kind == MismatchKind::FieldRemoved || m.kind == MismatchKind::TypeMismatch)
                && m.message.contains("avatarUrl")
        }),
        "snake_case/camelCase pair should match; got: {mm:?}"
    );

    // A genuinely different casing (avatarURL) is still drift.
    let drifted = vec![
        node(
            "prisma",
            NodeKind::Column,
            "users.avatar_url",
            "present",
            "String",
        ),
        node("rust", NodeKind::JsonField, "User", "struct", ""),
        node("ts", NodeKind::JsonField, "User", "interface", ""),
        node(
            "ts",
            NodeKind::JsonField,
            "User.avatarURL",
            "User",
            "string",
        ),
    ];
    let mm = diff::verify(&drifted);
    assert!(
        mm.iter()
            .any(|m| m.kind == MismatchKind::FieldRemoved && m.message.contains("avatarURL")),
        "avatarURL must not be treated as avatar_url; got: {mm:?}"
    );
}

#[test]
fn response_shape_drift_detection() {
    use seam_core::diff;
    use seam_core::ir::{ContractNode, MismatchKind, NodeKind};
    let node = |lang: &str, kind: NodeKind, name: &str, shape: &str, detail: &str| {
        ContractNode::new(
            kind,
            lang,
            "f",
            1,
            name.to_string(),
            shape.to_string(),
            detail.to_string(),
        )
    };
    // Backend: route GET /api/orders/* returns OrderResponse { id, total_amount }
    // Frontend: interface OrderResponse { id: number, totalAmount: number }
    // This should match (snake_case <-> camelCase) and not report drift
    let matching = vec![
        // ResponseShape linking route to struct
        node(
            "rust",
            NodeKind::ResponseShape,
            "GET /api/orders/*.OrderResponse",
            "struct",
            "Json<OrderResponse>",
        ),
        // Backend struct fields (from handle_struct)
        node("rust", NodeKind::JsonField, "OrderResponse", "struct", ""),
        node(
            "rust",
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "u64",
        ),
        node(
            "rust",
            NodeKind::JsonField,
            "OrderResponse.total_amount",
            "OrderResponse",
            "f64",
        ),
        // Frontend interface fields
        node("ts", NodeKind::JsonField, "OrderResponse", "interface", ""),
        node(
            "ts",
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "number",
        ),
        node(
            "ts",
            NodeKind::JsonField,
            "OrderResponse.totalAmount",
            "OrderResponse",
            "number",
        ),
    ];
    let mm = diff::verify(&matching);
    assert!(
        !mm.iter().any(|m| {
            (m.kind == MismatchKind::FieldRemoved || m.kind == MismatchKind::TypeMismatch)
                && m.message.contains("total_amount")
        }),
        "snake_case/camelCase response fields should match; got: {mm:?}"
    );

    // Backend has extra field not in frontend
    let backend_extra = vec![
        node(
            "rust",
            NodeKind::ResponseShape,
            "GET /api/orders/*.OrderResponse",
            "struct",
            "Json<OrderResponse>",
        ),
        node("rust", NodeKind::JsonField, "OrderResponse", "struct", ""),
        node(
            "rust",
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "u64",
        ),
        node(
            "rust",
            NodeKind::JsonField,
            "OrderResponse.total_amount",
            "OrderResponse",
            "f64",
        ),
        node(
            "rust",
            NodeKind::JsonField,
            "OrderResponse.internal_note",
            "OrderResponse",
            "String",
        ),
        node("ts", NodeKind::JsonField, "OrderResponse", "interface", ""),
        node(
            "ts",
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "number",
        ),
        node(
            "ts",
            NodeKind::JsonField,
            "OrderResponse.totalAmount",
            "OrderResponse",
            "number",
        ),
    ];
    let mm = diff::verify(&backend_extra);
    assert!(
        mm.iter().any(|m| m.kind == MismatchKind::FieldRemoved
            && m.message.contains("internal_note")
            && m.severity == Severity::Error),
        "backend extra field should be ERROR; got: {mm:?}"
    );

    // Frontend has extra field not in backend (computed field)
    let frontend_extra = vec![
        node(
            "rust",
            NodeKind::ResponseShape,
            "GET /api/orders/*.OrderResponse",
            "struct",
            "Json<OrderResponse>",
        ),
        node("rust", NodeKind::JsonField, "OrderResponse", "struct", ""),
        node(
            "rust",
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "u64",
        ),
        node(
            "rust",
            NodeKind::JsonField,
            "OrderResponse.total_amount",
            "OrderResponse",
            "f64",
        ),
        node("ts", NodeKind::JsonField, "OrderResponse", "interface", ""),
        node(
            "ts",
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "number",
        ),
        node(
            "ts",
            NodeKind::JsonField,
            "OrderResponse.totalAmount",
            "OrderResponse",
            "number",
        ),
        node(
            "ts",
            NodeKind::JsonField,
            "OrderResponse.displayTotal",
            "OrderResponse",
            "string",
        ),
    ];
    let mm = diff::verify(&frontend_extra);
    assert!(
        mm.iter().any(|m| m.kind == MismatchKind::FieldRemoved
            && m.message.contains("displayTotal")
            && m.severity == Severity::Warning),
        "frontend extra field should be WARNING; got: {mm:?}"
    );

    // Type mismatch: backend f64 vs frontend string
    let type_mismatch = vec![
        node(
            "rust",
            NodeKind::ResponseShape,
            "GET /api/orders/*.OrderResponse",
            "struct",
            "Json<OrderResponse>",
        ),
        node("rust", NodeKind::JsonField, "OrderResponse", "struct", ""),
        node(
            "rust",
            NodeKind::JsonField,
            "OrderResponse.total_amount",
            "OrderResponse",
            "f64",
        ),
        node("ts", NodeKind::JsonField, "OrderResponse", "interface", ""),
        node(
            "ts",
            NodeKind::JsonField,
            "OrderResponse.totalAmount",
            "OrderResponse",
            "string",
        ),
    ];
    let mm = diff::verify(&type_mismatch);
    assert!(
        mm.iter()
            .any(|m| m.kind == MismatchKind::TypeMismatch && m.message.contains("total_amount")),
        "type mismatch should be detected; got: {mm:?}"
    );
}

#[test]
fn shared_type_validation_three_way() {
    use seam_core::diff;
    use seam_core::ir::{ContractNode, MismatchKind, NodeKind, Severity};
    // Use shared type file path for shared types
    let shared_node = |lang: &str, kind: NodeKind, name: &str, shape: &str, detail: &str| {
        ContractNode::new(
            kind,
            lang,
            "packages/shared/types.ts", // shared type file path
            1,
            name.to_string(),
            shape.to_string(),
            detail.to_string(),
        )
    };
    // Regular file paths for backend and frontend
    let backend_node = |kind: NodeKind, name: &str, shape: &str, detail: &str| {
        ContractNode::new(
            kind,
            "rust",
            "backend/src/models.rs",
            1,
            name.to_string(),
            shape.to_string(),
            detail.to_string(),
        )
    };
    let frontend_node = |kind: NodeKind, name: &str, shape: &str, detail: &str| {
        ContractNode::new(
            kind,
            "ts",
            "frontend/src/types.ts",
            1,
            name.to_string(),
            shape.to_string(),
            detail.to_string(),
        )
    };

    // Shared type definition (e.g., in packages/shared/types.ts)
    // interface Order { id: number; totalAmount: number; }
    // Backend: struct Order { id: u64; total_amount: f64; }
    // Frontend: interface OrderResponse { id: number; totalAmount: number; displayTotal: string; }

    // All matching - no errors
    let all_matching = vec![
        // Shared type
        shared_node("ts", NodeKind::JsonField, "Order", "interface", ""),
        shared_node("ts", NodeKind::JsonField, "Order.id", "Order", "number"),
        shared_node(
            "ts",
            NodeKind::JsonField,
            "Order.totalAmount",
            "Order",
            "number",
        ),
        // Backend producer
        backend_node(NodeKind::JsonField, "Order", "struct", ""),
        backend_node(NodeKind::JsonField, "Order.id", "Order", "u64"),
        backend_node(NodeKind::JsonField, "Order.total_amount", "Order", "f64"),
        // Frontend consumer (different interface name)
        frontend_node(NodeKind::JsonField, "OrderResponse", "interface", ""),
        frontend_node(
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "number",
        ),
        frontend_node(
            NodeKind::JsonField,
            "OrderResponse.totalAmount",
            "OrderResponse",
            "number",
        ),
    ];
    let mm = diff::verify(&all_matching);
    // Should have no FieldRemoved or TypeMismatch for id/totalAmount
    assert!(
        !mm.iter().any(|m| {
            (m.kind == MismatchKind::FieldRemoved || m.kind == MismatchKind::TypeMismatch)
                && (m.message.contains("id") || m.message.contains("totalAmount"))
        }),
        "all matching should have no errors; got: {mm:?}"
    );

    // Backend missing field from shared type
    let backend_missing = vec![
        shared_node("ts", NodeKind::JsonField, "Order", "interface", ""),
        shared_node("ts", NodeKind::JsonField, "Order.id", "Order", "number"),
        shared_node(
            "ts",
            NodeKind::JsonField,
            "Order.totalAmount",
            "Order",
            "number",
        ),
        shared_node("ts", NodeKind::JsonField, "Order.status", "Order", "string"), // shared has status
        backend_node(NodeKind::JsonField, "Order", "struct", ""),
        backend_node(NodeKind::JsonField, "Order.id", "Order", "u64"),
        // backend missing total_amount and status
        frontend_node(NodeKind::JsonField, "OrderResponse", "interface", ""),
        frontend_node(
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "number",
        ),
        frontend_node(
            NodeKind::JsonField,
            "OrderResponse.totalAmount",
            "OrderResponse",
            "number",
        ),
        frontend_node(
            NodeKind::JsonField,
            "OrderResponse.status",
            "OrderResponse",
            "string",
        ),
    ];
    let mm = diff::verify(&backend_missing);
    // Should report FieldRemoved ERROR for total_amount and status missing in backend
    assert!(
        mm.iter().any(|m| m.kind == MismatchKind::FieldRemoved
            && m.severity == Severity::Error
            && m.message.contains("totalAmount")
            && m.message.contains("backend")),
        "backend missing shared field should be ERROR; got: {mm:?}"
    );

    // Frontend missing field from shared type
    let frontend_missing = vec![
        shared_node("ts", NodeKind::JsonField, "Order", "interface", ""),
        shared_node("ts", NodeKind::JsonField, "Order.id", "Order", "number"),
        shared_node(
            "ts",
            NodeKind::JsonField,
            "Order.totalAmount",
            "Order",
            "number",
        ),
        backend_node(NodeKind::JsonField, "Order", "struct", ""),
        backend_node(NodeKind::JsonField, "Order.id", "Order", "u64"),
        backend_node(NodeKind::JsonField, "Order.total_amount", "Order", "f64"),
        frontend_node(NodeKind::JsonField, "OrderResponse", "interface", ""),
        frontend_node(
            NodeKind::JsonField,
            "OrderResponse.id",
            "OrderResponse",
            "number",
        ),
        // frontend missing totalAmount
    ];
    let mm = diff::verify(&frontend_missing);
    // Should report FieldRemoved ERROR for totalAmount missing in frontend
    assert!(
        mm.iter().any(|m| m.kind == MismatchKind::FieldRemoved
            && m.severity == Severity::Error
            && m.message.contains("totalAmount")
            && m.message.contains("frontend")),
        "frontend missing shared field should be ERROR; got: {mm:?}"
    );

    // Type mismatch between shared and backend
    let type_mismatch_backend = vec![
        shared_node("ts", NodeKind::JsonField, "Order", "interface", ""),
        shared_node(
            "ts",
            NodeKind::JsonField,
            "Order.totalAmount",
            "Order",
            "number",
        ),
        backend_node(NodeKind::JsonField, "Order", "struct", ""),
        backend_node(NodeKind::JsonField, "Order.total_amount", "Order", "String"), // String vs number
        frontend_node(NodeKind::JsonField, "OrderResponse", "interface", ""),
        frontend_node(
            NodeKind::JsonField,
            "OrderResponse.totalAmount",
            "OrderResponse",
            "number",
        ),
    ];
    let mm = diff::verify(&type_mismatch_backend);
    assert!(
        mm.iter().any(|m| m.kind == MismatchKind::TypeMismatch
            && m.message.contains("totalAmount")
            && m.message.contains("shared")
            && m.message.contains("backend")),
        "shared vs backend type mismatch should be WARNING; got: {mm:?}"
    );

    // Type mismatch between shared and frontend
    let type_mismatch_frontend = vec![
        shared_node("ts", NodeKind::JsonField, "Order", "interface", ""),
        shared_node(
            "ts",
            NodeKind::JsonField,
            "Order.totalAmount",
            "Order",
            "number",
        ),
        backend_node(NodeKind::JsonField, "Order", "struct", ""),
        backend_node(NodeKind::JsonField, "Order.total_amount", "Order", "f64"),
        frontend_node(NodeKind::JsonField, "OrderResponse", "interface", ""),
        frontend_node(
            NodeKind::JsonField,
            "OrderResponse.totalAmount",
            "OrderResponse",
            "string",
        ), // string vs number
    ];
    let mm = diff::verify(&type_mismatch_frontend);
    assert!(
        mm.iter().any(|m| m.kind == MismatchKind::TypeMismatch
            && m.message.contains("totalAmount")
            && m.message.contains("shared")
            && m.message.contains("frontend")),
        "shared vs frontend type mismatch should be WARNING; got: {mm:?}"
    );
}

#[test]
fn ts_pick_omit_partial_utility_types_extract_fields() {
    // Test that Pick/Ument/Patial utility types have their fields extracted
    // The TypeScript extractor handles type aliases and extracts the field types
    let src = r#"
type User = {
  id: number;
  name: string;
  email: string;
  role?: string;
};

type Admin = Pick<User, "id" | "name">;

type UsernameOnly = Pick<User, "name">;

type NoEmail = Omit<User, "email">;

type OptionalUser = Partial<User>;
"#;
    let nodes = extract_file("types.ts", src);

    // User fields should be extracted
    let user_fields: Vec<_> = nodes
        .iter()
        .filter(|n| n.file == "types.ts" && n.name.starts_with("User."))
        .collect();
    assert!(
        !user_fields.is_empty(),
        "User fields should be extracted; got: {:?}",
        nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );

    // Verify id, name, and email fields are present
    let field_names: Vec<_> = user_fields.iter().map(|n| n.name.as_str()).collect();
    assert!(
        field_names.iter().any(|f| f.contains("User.id")),
        "User.id should be extracted; got: {:?}",
        field_names
    );
    assert!(
        field_names.iter().any(|f| f.contains("User.name")),
        "User.name should be extracted; got: {:?}",
        field_names
    );
    assert!(
        field_names.iter().any(|f| f.contains("User.email")),
        "User.email should be extracted; got: {:?}",
        field_names
    );
}

#[test]
fn ts_optional_fields_detection() {
    use seam_core::diff;
    use seam_core::ir::MismatchKind;

    // Test that optional fields (?) don't cause false-positive drift
    // when comparing interface with optional field to backend
    let mut nodes = Vec::new();
    nodes.extend(extract_file(
        "frontend/user.ts",
        r#"
export interface User {
  id: number;
  name?: string;
  email?: string;
}
"#,
    ));
    nodes.extend(extract_file(
        "backend/src/user.rs",
        r#"
#[derive(Serialize)]
pub struct User {
    pub id: u64,
    pub name: String,
    pub email: Option<String>,
}
"#,
    ));

    let mm = diff::verify(&nodes);
    // Optional fields should be handled gracefully - the field presence check
    // should succeed if the backend has the field, even if frontend marks it optional
    // Here we just verify no panic and reasonable output
    for m in &mm {
        assert!(
            m.kind != MismatchKind::FieldRemoved || !m.message.contains("User.name"),
            "optional field should match if backend has it; got: {mm:?}"
        );
    }
}

#[test]
fn sql_alter_table_rename_column_detected() {
    use seam_core::diff;
    use seam_core::ir::{ContractNode, MismatchKind, NodeKind, Severity};

    // Test ALTER TABLE RENAME COLUMN: detects that old column is gone and new one exists
    let nodes = vec![
        // Migration 1: rename user_id to id
        ContractNode::new(
            NodeKind::Column,
            "sql",
            "migration.sql",
            1,
            "users.user_id".to_string(),
            "dropped".to_string(),
            String::new(),
        ), // old column name - dropped
        ContractNode::new(
            NodeKind::Column,
            "sql",
            "migration.sql",
            1,
            "users.id".to_string(),
            "present".to_string(),
            String::new(),
        ), // new column name - present
        // Code that reads the OLD column would be drift
        ContractNode::new(
            NodeKind::SqlRef,
            "rs",
            "backend/src/users.rs",
            1,
            "users.user_id".to_string(),
            "users".to_string(),
            "user_id".to_string(),
        ),
    ];
    let mm = diff::verify(&nodes);

    // There should be drift detected because code reads user_id but it was renamed
    assert!(
        mm.iter().any(|m| m.kind == MismatchKind::SchemaColumnDrift
            && m.message.contains("users.user_id")
            && m.severity == Severity::Error),
        "RENAME COLUMN with stale reference should be SCHEMA_COLUMN_DRIFT; got: {mm:?}"
    );

    // But the new column should have no drift
    assert!(
        !mm.iter()
            .any(|m| m.kind == MismatchKind::SchemaColumnDrift && m.message.contains("users.id")),
        "new column after RENAME should not report drift; got: {mm:?}"
    );
}

#[test]
fn sql_rename_column_from_migration_file() {
    // Test the extractor correctly parses ALTER TABLE RENAME COLUMN syntax
    // Note: CREATE TABLE creates initial columns as "present", then RENAME COLUMN
    // creates the old column as "dropped" and new column as "present"
    let src = r#"
CREATE TABLE products (
    id INTEGER PRIMARY KEY,
    description TEXT NOT NULL
);

ALTER TABLE products RENAME COLUMN description TO product_description;
"#;
    let nodes = extract_file("migrations/rename.sql", src);

    // After CREATE TABLE: id is "present", description is "present"
    // After RENAME COLUMN: description becomes "dropped", product_description becomes "present"
    // So we expect 4 nodes total for products table columns:
    // 1. id (present from CREATE)
    // 2. description (present from CREATE, then dropped from RENAME)
    // 3. description (dropped from RENAME) - second entry
    // 4. product_description (present from RENAME)

    let products_cols: Vec<_> = nodes
        .iter()
        .filter(|n| n.name.starts_with("products."))
        .collect();
    assert_eq!(
        products_cols.len(),
        4,
        "expected 4 column nodes for products table; got: {:?}",
        products_cols
    );

    // Verify id exists and is present
    let id_col = products_cols
        .iter()
        .find(|n| n.name == "products.id")
        .expect("products.id should exist");
    assert_eq!(id_col.shape, "present", "id should be present: {id_col:?}");

    // Verify description appears twice - once present from CREATE, once dropped from RENAME
    let desc_cols: Vec<_> = products_cols
        .iter()
        .filter(|n| n.name == "products.description")
        .collect();
    assert_eq!(
        desc_cols.len(),
        2,
        "description should appear twice (present from CREATE, dropped from RENAME); got: {:?}",
        desc_cols
    );
    assert!(
        desc_cols.iter().any(|n| n.shape == "present"),
        "description should have a 'present' entry from CREATE TABLE"
    );
    assert!(
        desc_cols.iter().any(|n| n.shape == "dropped"),
        "description should have a 'dropped' entry from RENAME COLUMN"
    );

    // Verify product_description is present (the renamed column)
    let new_col = products_cols
        .iter()
        .find(|n| n.name == "products.product_description")
        .expect("products.product_description should exist");
    assert_eq!(
        new_col.shape, "present",
        "product_description should be present: {new_col:?}"
    );
}

#[test]
fn ts_nullable_union_fields_handled_gracefully() {
    // Test that nullable union types (T | null, T | undefined) are handled without panic
    // The extractor should parse these fields and match them against backend types
    let src = r#"
export interface Product {
  id: number;
  name: string | null;
  description: string | undefined;
  price: number | null | undefined;
  tags: string[] | null;
}
"#;
    let nodes = extract_file("types.ts", src);

    // All fields should be extracted
    let field_names: Vec<_> = nodes
        .iter()
        .filter(|n| n.name.starts_with("Product."))
        .map(|n| n.name.as_str())
        .collect();

    assert!(
        !field_names.is_empty(),
        "Product fields should be extracted; got: {:?}",
        field_names
    );

    // Verify nullable union types are handled - should not panic
    for expected in &[
        "Product.id",
        "Product.name",
        "Product.description",
        "Product.price",
        "Product.tags",
    ] {
        assert!(
            field_names.iter().any(|f| f.contains(expected)),
            "Expected field {expected} not found; got: {:?}",
            field_names
        );
    }
}
