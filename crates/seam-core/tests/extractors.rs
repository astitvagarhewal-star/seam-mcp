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

// ---------------------------------------------------------------------------
// GraphQL SDL extractor
// ---------------------------------------------------------------------------

fn graphql_field<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing GraphQL node `{name}`; got: {:?}",
                nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
            )
        })
}

#[test]
fn graphql_type_fields_and_scalar_mapping() {
    let src = r##"
"""An order."""
type Order {
  id: ID!
  total: Float
  count: Int!
  active: Boolean
  note: String
}
"##;
    let nodes = extract_file("schema/orders.graphql", src);
    assert_eq!(graphql_field(&nodes, "Order").shape, "type");
    assert_eq!(graphql_field(&nodes, "Order.id").detail, "string");
    assert_eq!(graphql_field(&nodes, "Order.total").detail, "number");
    assert_eq!(graphql_field(&nodes, "Order.count").detail, "number");
    assert_eq!(graphql_field(&nodes, "Order.active").detail, "boolean");
    assert_eq!(graphql_field(&nodes, "Order.note").detail, "string");
    assert!(nodes.iter().all(|n| n.lang == "graphql"));
}

#[test]
fn graphql_non_null_and_list_modifiers() {
    let src = r##"
type Cart {
  tags: [String!]!
  matrix: [[Int!]!]!
  items: [Item!]!
  maybeItems: [Item]
}
"##;
    let nodes = extract_file("cart.graphql", src);
    assert_eq!(graphql_field(&nodes, "Cart.tags").detail, "unknown[]");
    assert_eq!(graphql_field(&nodes, "Cart.matrix").detail, "unknown[]");
    assert_eq!(graphql_field(&nodes, "Cart.items").detail, "unknown[]");
    assert_eq!(graphql_field(&nodes, "Cart.maybeItems").detail, "unknown[]");
}

#[test]
fn graphql_input_type_fields() {
    let src = r##"
input CreateOrderInput {
  customerId: ID!
  lines: [LineInput!]!
  coupon: String
}
"##;
    let nodes = extract_file("inputs.graphql", src);
    assert_eq!(graphql_field(&nodes, "CreateOrderInput").shape, "input");
    assert_eq!(
        graphql_field(&nodes, "CreateOrderInput.customerId").detail,
        "string"
    );
    assert_eq!(
        graphql_field(&nodes, "CreateOrderInput.lines").detail,
        "unknown[]"
    );
    assert_eq!(
        graphql_field(&nodes, "CreateOrderInput.coupon").detail,
        "string"
    );
}

#[test]
fn graphql_enum_values_and_directives() {
    let src = r##"
enum OrderStatus {
  PENDING
  PAID @deprecated(reason: "use CAPTURED")
  CAPTURED
}
"##;
    let nodes = extract_file("enums.graphql", src);
    let status = graphql_field(&nodes, "OrderStatus");
    assert_eq!(status.shape, "enum");
    assert_eq!(status.detail, "PENDING|PAID|CAPTURED");
    assert_eq!(
        graphql_field(&nodes, "OrderStatus.PAID").detail,
        "enum_value"
    );
    assert!(
        !nodes.iter().any(|n| n.name.contains("reason")),
        "directive arguments must not become enum values: {:?}",
        nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
}

#[test]
fn graphql_scalar_definitions_and_custom_types() {
    let src = r##"
scalar DateTime
scalar JSON
scalar Upload

type Event {
  at: DateTime!
  payload: JSON
  upload: Upload
  status: OrderStatus
}
"##;
    let nodes = extract_file("scalars.graphql", src);
    assert_eq!(graphql_field(&nodes, "DateTime").shape, "scalar");
    assert_eq!(graphql_field(&nodes, "DateTime").detail, "string");
    assert_eq!(graphql_field(&nodes, "JSON").detail, "object");
    assert_eq!(graphql_field(&nodes, "Upload").detail, "Upload");
    assert_eq!(graphql_field(&nodes, "Event.at").detail, "string");
    assert_eq!(graphql_field(&nodes, "Event.payload").detail, "object");
    assert_eq!(graphql_field(&nodes, "Event.upload").detail, "Upload");
    assert_eq!(graphql_field(&nodes, "Event.status").detail, "OrderStatus");
}

#[test]
fn graphql_interface_and_union_definitions() {
    let src = r##"
interface Node {
  id: ID!
}

type User implements Node {
  id: ID!
  name: String
}

union SearchResult = User | Order
"##;
    let nodes = extract_file("abstract.graphql", src);
    assert_eq!(graphql_field(&nodes, "Node").shape, "interface");
    assert_eq!(graphql_field(&nodes, "Node.id").detail, "string");
    assert_eq!(graphql_field(&nodes, "User").shape, "type");
    assert_eq!(graphql_field(&nodes, "SearchResult").shape, "union");
    assert_eq!(graphql_field(&nodes, "SearchResult").detail, "User|Order");
}

#[test]
fn graphql_descriptions_and_field_arguments_do_not_leak() {
    let src = r##"
"""
A user.
"""
type User @key(fields: "id") {
  "the id"
  id: ID! @external
  name: String @deprecated(reason: "old")
  friends(first: Int = 10, after: String): [User!]!
}
"##;
    let nodes = extract_file("described.graphql", src);
    let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains(&"User.id"), "names: {names:?}");
    assert!(names.contains(&"User.name"), "names: {names:?}");
    assert!(names.contains(&"User.friends"), "names: {names:?}");
    for leaked in ["the id", "fields", "reason", "first", "after"] {
        assert!(
            !nodes.iter().any(|n| n.name.contains(leaked)),
            "`{leaked}` leaked into nodes: {names:?}"
        );
    }
}

#[test]
fn graphql_comments_are_ignored() {
    let src = r##"
# type Fake { id: String }
# input NotReal { value: Int }
type Real {
  # password: String
  id: ID!
}
"##;
    let nodes = extract_file("comments.graphql", src);
    assert!(nodes.iter().all(|n| !n.name.contains("Fake")));
    assert!(nodes.iter().all(|n| !n.name.contains("NotReal")));
    assert!(nodes.iter().all(|n| !n.name.contains("password")));
    assert_eq!(graphql_field(&nodes, "Real.id").detail, "string");
}

#[test]
fn graphql_gql_extension_is_dispatched() {
    let nodes = extract_file("schema.gql", "type Ping { ok: Boolean! }\n");
    assert_eq!(graphql_field(&nodes, "Ping.ok").detail, "boolean");
}

#[test]
fn graphql_field_default_values_are_skipped() {
    let src = r##"
type Query {
  orders(first: Int = 10, filter: FilterInput = { status: PAID }): [Order!]!
  order(id: ID!): Order
}
"##;
    let nodes = extract_file("query.graphql", src);
    assert_eq!(graphql_field(&nodes, "Query.orders").detail, "unknown[]");
    assert_eq!(graphql_field(&nodes, "Query.order").detail, "Order");
    for leaked in ["first", "filter", "status"] {
        assert!(
            !nodes.iter().any(|n| n.name == format!("Query.{leaked}")),
            "default/argument `{leaked}` leaked into fields"
        );
    }
}

#[test]
fn graphql_extend_type_adds_fields() {
    let src = r##"
type User {
  id: ID!
}

extend type User {
  email: String
  roles: [String!]!
}
"##;
    let nodes = extract_file("extend.graphql", src);
    assert_eq!(graphql_field(&nodes, "User.id").detail, "string");
    assert_eq!(graphql_field(&nodes, "User.email").detail, "string");
    assert_eq!(graphql_field(&nodes, "User.roles").detail, "unknown[]");
}

#[test]
fn graphql_multiple_definitions_and_underscores() {
    let src = r##"
type user_profile {
  user_id: ID!
  display_name: String
}

type audit_log {
  event_type: String!
  created_at: DateTime!
}
"##;
    let nodes = extract_file("multi.graphql", src);
    assert_eq!(
        graphql_field(&nodes, "user_profile.user_id").detail,
        "string"
    );
    assert_eq!(
        graphql_field(&nodes, "user_profile.display_name").detail,
        "string"
    );
    assert_eq!(
        graphql_field(&nodes, "audit_log.event_type").detail,
        "string"
    );
    assert_eq!(
        graphql_field(&nodes, "audit_log.created_at").detail,
        "string"
    );
}

#[test]
fn graphql_seam_ignore_suppresses_private_fields() {
    let src = r##"
type User {
  id: ID!
  password_hash: String # seam-ignore
  # seam-ignore
  token: String
  email: String
}
"##;
    let nodes = extract_file("private.graphql", src);
    assert!(nodes.iter().any(|n| n.name == "User.id"));
    assert!(nodes.iter().any(|n| n.name == "User.email"));
    assert!(
        !nodes.iter().any(|n| n.name == "User.password_hash"),
        "inline seam-ignore must suppress the field"
    );
    assert!(
        !nodes.iter().any(|n| n.name == "User.token"),
        "standalone seam-ignore must suppress the next line"
    );
}

#[test]
fn graphql_empty_and_malformed_input_does_not_panic() {
    assert!(extract_file("empty.graphql", "").is_empty());
    let nodes = extract_file("broken.graphql", "type { id: } input");
    assert!(nodes.iter().all(|n| n.kind == NodeKind::JsonField));
}

#[test]
fn graphql_union_and_enum_in_one_schema() {
    let src = r##"
enum Role { ADMIN USER }
union Actor = User | Admin
type Account {
  role: Role!
  owner: Actor
}
"##;
    let nodes = extract_file("combined.graphql", src);
    assert_eq!(graphql_field(&nodes, "Role").detail, "ADMIN|USER");
    assert_eq!(graphql_field(&nodes, "Actor").detail, "User|Admin");
    assert_eq!(graphql_field(&nodes, "Account.role").detail, "Role");
    assert_eq!(graphql_field(&nodes, "Account.owner").detail, "Actor");
}

// ---------------------------------------------------------------------------
// OpenAPI 3.x / Swagger 2.0 extractor
// ---------------------------------------------------------------------------

fn openapi_field<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing OpenAPI node `{name}`; got: {:?}",
                nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
            )
        })
}

#[test]
fn openapi_json_components_schemas_and_required_fields() {
    let src = r##"
{
  "openapi": "3.0.3",
  "components": {
    "schemas": {
      "User": {
        "type": "object",
        "required": ["id", "email"],
        "properties": {
          "id": { "type": "integer", "format": "int64" },
          "email": { "type": "string", "format": "email" },
          "nickname": { "type": "string" }
        }
      }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", src);
    assert_eq!(openapi_field(&nodes, "User").shape, "schema");
    assert_eq!(openapi_field(&nodes, "User.id").detail, "number");
    assert_eq!(openapi_field(&nodes, "User.email").detail, "string");
    assert_eq!(
        openapi_field(&nodes, "User.nickname").detail,
        "string | null",
        "fields outside the required array are optional"
    );
}

#[test]
fn openapi_json_refs_and_formats() {
    let src = r##"
{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "Address": { "type": "object", "properties": { "city": { "type": "string" } } },
      "Profile": {
        "type": "object",
        "required": ["address", "createdAt", "uuid"],
        "properties": {
          "address": { "$ref": "#/components/schemas/Address" },
          "createdAt": { "type": "string", "format": "date-time" },
          "uuid": { "type": "string", "format": "uuid" },
          "big": { "type": "string", "format": "int64" }
        }
      }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", src);
    assert_eq!(openapi_field(&nodes, "Profile.address").detail, "Address");
    assert_eq!(openapi_field(&nodes, "Profile.createdAt").detail, "string");
    assert_eq!(openapi_field(&nodes, "Profile.uuid").detail, "string");
    assert_eq!(openapi_field(&nodes, "Profile.big").detail, "number | null");
}

#[test]
fn openapi_json_optional_and_nullable_fields() {
    let src = r##"
{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "Order": {
        "type": "object",
        "required": ["id"],
        "properties": {
          "id": { "type": "string" },
          "note": { "type": "string" },
          "coupon": { "type": "string", "nullable": true }
        }
      }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", src);
    assert_eq!(openapi_field(&nodes, "Order.id").detail, "string");
    assert_eq!(openapi_field(&nodes, "Order.note").detail, "string | null");
    assert_eq!(
        openapi_field(&nodes, "Order.coupon").detail,
        "string | null"
    );
}

#[test]
fn openapi_json_arrays_and_nested_objects() {
    let src = r##"
{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "Cart": {
        "type": "object",
        "properties": {
          "items": { "type": "array", "items": { "$ref": "#/components/schemas/Item" } },
          "meta": { "type": "object", "properties": { "source": { "type": "string" } } }
        }
      }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", src);
    assert_eq!(
        openapi_field(&nodes, "Cart.items").detail,
        "unknown[] | null"
    );
    assert_eq!(openapi_field(&nodes, "Cart.meta").detail, "object | null");
}

#[test]
fn swagger_json_definitions_are_extracted() {
    let src = r##"
{
  "swagger": "2.0",
  "definitions": {
    "Pet": {
      "type": "object",
      "required": ["name"],
      "properties": {
        "name": { "type": "string" },
        "age": { "type": "integer", "format": "int32" }
      }
    }
  }
}
"##;
    let nodes = extract_file("swagger.json", src);
    assert_eq!(openapi_field(&nodes, "Pet").shape, "schema");
    assert_eq!(openapi_field(&nodes, "Pet.name").detail, "string");
    assert_eq!(openapi_field(&nodes, "Pet.age").detail, "number | null");
}

#[test]
fn openapi_yaml_components_schemas() {
    let src = r##"
openapi: 3.0.3
info:
  title: Shop
  version: "1.0"
components:
  schemas:
    User:
      type: object
      required:
        - id
        - email
      properties:
        id:
          type: integer
          format: int64
        email:
          type: string
          format: email
        nickname:
          type: string
"##;
    let nodes = extract_file("openapi.yaml", src);
    assert_eq!(openapi_field(&nodes, "User.id").detail, "number");
    assert_eq!(openapi_field(&nodes, "User.email").detail, "string");
    assert_eq!(
        openapi_field(&nodes, "User.nickname").detail,
        "string | null"
    );
}

#[test]
fn swagger_yaml_definitions_with_block_required() {
    let src = r##"
swagger: "2.0"
definitions:
  Pet:
    type: object
    required:
      - name
      - id
    properties:
      id:
        type: integer
      name:
        type: string
      tag:
        type: string
"##;
    let nodes = extract_file("swagger.yml", src);
    assert_eq!(openapi_field(&nodes, "Pet.id").detail, "number");
    assert_eq!(openapi_field(&nodes, "Pet.name").detail, "string");
    assert_eq!(openapi_field(&nodes, "Pet.tag").detail, "string | null");
}

#[test]
fn openapi_yaml_flow_style_collections() {
    let src = r##"
openapi: 3.0.0
components:
  schemas:
    User:
      type: object
      required: [id, email]
      properties:
        id: { type: string, format: uuid }
        email: { type: string }
        roles:
          type: array
          items: { type: string }
"##;
    let nodes = extract_file("openapi.yml", src);
    assert_eq!(openapi_field(&nodes, "User.id").detail, "string");
    assert_eq!(openapi_field(&nodes, "User.email").detail, "string");
    assert_eq!(
        openapi_field(&nodes, "User.roles").detail,
        "unknown[] | null"
    );
}

#[test]
fn openapi_allof_merges_inline_and_referenced_members() {
    let src = r##"
{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "Base": {
        "type": "object",
        "required": ["id"],
        "properties": { "id": { "type": "string" } }
      },
      "Timestamps": {
        "type": "object",
        "properties": { "createdAt": { "type": "string", "format": "date-time" } }
      },
      "Order": {
        "allOf": [
          { "$ref": "#/components/schemas/Base" },
          { "$ref": "#/components/schemas/Timestamps" },
          {
            "type": "object",
            "required": ["total"],
            "properties": { "total": { "type": "number" } }
          }
        ]
      }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", src);
    assert_eq!(openapi_field(&nodes, "Order.id").detail, "string");
    assert_eq!(
        openapi_field(&nodes, "Order.createdAt").detail,
        "string | null"
    );
    assert_eq!(openapi_field(&nodes, "Order.total").detail, "number");
}

#[test]
fn openapi_non_spec_and_invalid_documents_are_ignored() {
    assert!(extract_file("package.json", r##"{"name":"demo","version":"1.0.0"}"##).is_empty());
    assert!(extract_file("openapi.json", "{ not json").is_empty());
    assert!(extract_file("openapi.yaml", "components: [unterminated").is_empty());
}

#[test]
fn openapi_seam_ignore_suppresses_property() {
    let src = r##"
openapi: 3.0.0
components:
  schemas:
    User:
      type: object
      properties:
        id:
          type: string
        passwordHash: # seam-ignore
          type: string
        email:
          type: string
"##;
    let nodes = extract_file("openapi.yaml", src);
    assert!(nodes.iter().any(|n| n.name == "User.id"));
    assert!(nodes.iter().any(|n| n.name == "User.email"));
    assert!(
        !nodes.iter().any(|n| n.name == "User.passwordHash"),
        "seam-ignore must suppress the property"
    );
}

#[test]
fn openapi_31_type_arrays_and_nullable() {
    let src = r##"
{
  "openapi": "3.1.0",
  "components": {
    "schemas": {
      "User": {
        "type": "object",
        "required": ["id"],
        "properties": {
          "id": { "type": "string" },
          "nickname": { "type": ["string", "null"] }
        }
      }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", src);
    assert_eq!(openapi_field(&nodes, "User.id").detail, "string");
    assert_eq!(
        openapi_field(&nodes, "User.nickname").detail,
        "string | null"
    );
}

#[test]
fn openapi_enum_without_explicit_type_is_inferred() {
    let src = r##"
{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "Status": { "enum": ["pending", "paid"] },
      "Priority": { "enum": [1, 2, 3] }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", src);
    assert_eq!(openapi_field(&nodes, "Status").detail, "string");
    assert_eq!(openapi_field(&nodes, "Priority").detail, "number");
}

#[test]
fn openapi_yaml_descriptions_and_block_scalars_are_skipped() {
    let src = r##"
openapi: 3.0.0
components:
  schemas:
    User:
      description: |
        A user with a multiline
        description: not a property
      type: object
      properties:
        id:
          type: string
          description: >
            the user id
        email:
          type: string
"##;
    let nodes = extract_file("openapi.yaml", src);
    assert!(nodes.iter().any(|n| n.name == "User.id"));
    assert!(nodes.iter().any(|n| n.name == "User.email"));
    assert!(
        !nodes.iter().any(|n| n.name.contains("description")),
        "block scalar text must not become fields: {:?}",
        nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
}

#[test]
fn openapi_optional_ref_keeps_reference_name() {
    let src = r##"
{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "Address": { "type": "object", "properties": { "city": { "type": "string" } } },
      "User": {
        "type": "object",
        "properties": {
          "address": { "$ref": "#/components/schemas/Address" }
        }
      }
    }
  }
}
"##;
    let nodes = extract_file("openapi.json", src);
    assert_eq!(
        openapi_field(&nodes, "User.address").detail,
        "Address | null"
    );
}

#[test]
fn swagger_yaml_nested_definition_properties() {
    let src = r##"
swagger: "2.0"
definitions:
  Order:
    type: object
    required:
      - id
    properties:
      id:
        type: integer
        format: int64
      customer:
        $ref: "#/definitions/Customer"
      lines:
        type: array
        items:
          $ref: "#/definitions/Line"
  Customer:
    type: object
    properties:
      name:
        type: string
"##;
    let nodes = extract_file("swagger.yaml", src);
    assert_eq!(openapi_field(&nodes, "Order.id").detail, "number");
    assert_eq!(
        openapi_field(&nodes, "Order.customer").detail,
        "Customer | null"
    );
    assert_eq!(
        openapi_field(&nodes, "Order.lines").detail,
        "unknown[] | null"
    );
    assert_eq!(
        openapi_field(&nodes, "Customer.name").detail,
        "string | null"
    );
}

// ---------------------------------------------------------------------------
// Inline `seam-ignore` suppression and extractor edge cases
// ---------------------------------------------------------------------------

#[test]
fn ts_seam_ignore_suppresses_inline_and_preceding_field() {
    let src = r##"
export interface User {
  id: number;
  password_hash: string; // seam-ignore
  // seam-ignore
  password_salt: string;
  email: string;
}
"##;
    let nodes = extract_file("web/user.ts", src);
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "User.id"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "User.email"));
    assert!(
        !nodes
            .iter()
            .any(|n| n.kind == NodeKind::JsonField && n.name == "User.password_hash"),
        "inline seam-ignore must suppress the field"
    );
    assert!(
        !nodes
            .iter()
            .any(|n| n.kind == NodeKind::JsonField && n.name == "User.password_salt"),
        "preceding seam-ignore must suppress the field"
    );
}

#[test]
fn ts_seam_ignore_inside_string_literal_is_not_a_directive() {
    let src = r##"
const banner = "// seam-ignore";
export interface User {
  id: number;
  email: string;
}
"##;
    let nodes = extract_file("web/user.ts", src);
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "User.id"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "User.email"));
}

#[test]
fn rust_seam_ignore_inline_and_attribute_lines() {
    let src = r##"
#[derive(Serialize)]
pub struct User {
    pub id: u64,
    pub password_hash: String, // seam-ignore
    // seam-ignore
    #[serde(rename = "token")]
    pub token: String,
    pub email: String,
}
"##;
    let nodes = extract_file("backend/src/user.rs", src);
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "User.id"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "User.email"));
    assert!(
        !nodes
            .iter()
            .any(|n| n.kind == NodeKind::JsonField && n.name == "User.password_hash"),
        "inline seam-ignore must suppress the Rust field"
    );
    assert!(
        !nodes
            .iter()
            .any(|n| n.kind == NodeKind::JsonField && n.name == "User.token"),
        "seam-ignore above a serde attribute must suppress the field"
    );
}

#[test]
fn python_typeddict_fields_extracted() {
    let src = r##"
from typing import TypedDict

class OrderPayload(TypedDict):
    id: int
    total_amount: float
    note: str
"##;
    let nodes = extract_file("app/schemas.py", src);
    assert_eq!(
        nodes
            .iter()
            .find(|n| n.name == "OrderPayload.total_amount")
            .map(|n| n.detail.as_str()),
        Some("float")
    );
    assert!(nodes.iter().any(|n| n.name == "OrderPayload.id"));
    assert!(nodes.iter().any(|n| n.name == "OrderPayload.note"));
}

#[test]
fn python_dataclass_fields_extracted() {
    let src = r##"
from dataclasses import dataclass

@dataclass
class User:
    id: int
    email: str
    nickname: str | None = None
"##;
    let nodes = extract_file("app/models.py", src);
    assert!(nodes.iter().any(|n| n.name == "User"));
    assert!(nodes
        .iter()
        .any(|n| n.name == "User.id" && n.detail == "int"));
    assert!(nodes
        .iter()
        .any(|n| n.name == "User.email" && n.detail == "str"));
    assert!(nodes.iter().any(|n| n.name == "User.nickname"));
}

#[test]
fn python_pydantic_field_alias_extracted() {
    let src = r##"
from pydantic import BaseModel, Field

class User(BaseModel):
    full_name: str = Field(..., alias="fullName")
    password_hash: str = Field(..., serialization_alias="passwordHash")
    email: str
"##;
    let nodes = extract_file("app/schemas.py", src);
    assert!(
        nodes
            .iter()
            .any(|n| n.name == "User.fullName" && n.detail == "str"),
        "Field(alias=...) must win over the Python attribute name: {:?}",
        nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    assert!(nodes
        .iter()
        .any(|n| n.name == "User.passwordHash" && n.detail == "str"));
    assert!(nodes.iter().any(|n| n.name == "User.email"));
}

#[test]
fn python_seam_ignore_suppresses_private_fields() {
    let src = r##"
from pydantic import BaseModel

class User(BaseModel):
    id: int
    password_hash: str  # seam-ignore
    # seam-ignore
    password_salt: str
    email: str
"##;
    let nodes = extract_file("app/schemas.py", src);
    assert!(nodes.iter().any(|n| n.name == "User.id"));
    assert!(nodes.iter().any(|n| n.name == "User.email"));
    assert!(
        !nodes.iter().any(|n| n.name == "User.password_hash"),
        "inline # seam-ignore must suppress the Pydantic field"
    );
    assert!(
        !nodes.iter().any(|n| n.name == "User.password_salt"),
        "preceding # seam-ignore must suppress the Pydantic field"
    );
}

#[test]
fn go_json_omitempty_and_dash_tags() {
    let src = r##"
package main

type User struct {
    ID           int    `json:"id"`
    Name         string `json:"name,omitempty"`
    Legacy       string `json:"-"`
    Untagged     string
    EmptyTag     string `json:",omitempty"`
    NumericID    int    `json:"numericId,string"`
}
"##;
    let nodes = extract_file("main.go", src);
    let names: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && n.name.contains('.'))
        .map(|n| n.name.as_str())
        .collect();
    assert!(names.contains(&"User.id"), "names: {names:?}");
    assert!(names.contains(&"User.name"), "names: {names:?}");
    assert!(
        !names.contains(&"User.Legacy"),
        "json:\"-\" must be skipped: {names:?}"
    );
    assert!(names.contains(&"User.EmptyTag"), "names: {names:?}");
    assert!(names.contains(&"User.numericId"), "names: {names:?}");
}

#[test]
fn go_seam_ignore_suppresses_private_field() {
    let src = r##"
package main

type User struct {
    ID           int    `json:"id"`
    PasswordHash string `json:"password_hash"` // seam-ignore
    Email        string `json:"email"`
}
"##;
    let nodes = extract_file("main.go", src);
    let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains(&"User.id"), "names: {names:?}");
    assert!(names.contains(&"User.email"), "names: {names:?}");
    assert!(
        !names.contains(&"User.password_hash"),
        "seam-ignore must suppress the Go field: {names:?}"
    );
}

#[test]
fn sql_seam_ignore_suppresses_create_and_alter_columns() {
    let src = r##"
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  password_hash TEXT, -- seam-ignore
  email TEXT
);

ALTER TABLE users ADD COLUMN token TEXT; -- seam-ignore
ALTER TABLE users DROP COLUMN legacy; -- seam-ignore
"##;
    let nodes = extract_file("migrations/001_users.sql", src);
    let cols: Vec<(&str, &str)> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .map(|n| (n.name.as_str(), n.shape.as_str()))
        .collect();
    assert!(cols.contains(&("users.id", "present")), "cols: {cols:?}");
    assert!(cols.contains(&("users.email", "present")), "cols: {cols:?}");
    assert!(
        !cols.iter().any(|(name, _)| *name == "users.password_hash"),
        "seam-ignore must suppress the CREATE TABLE column: {cols:?}"
    );
    assert!(
        !cols.iter().any(|(name, _)| *name == "users.token"),
        "seam-ignore must suppress ALTER TABLE ADD COLUMN: {cols:?}"
    );
    assert!(
        !cols.iter().any(|(name, _)| *name == "users.legacy"),
        "seam-ignore must suppress ALTER TABLE DROP COLUMN: {cols:?}"
    );
}

#[test]
fn sql_rename_column_with_schema_and_quoted_identifiers() {
    let src = r##"
ALTER TABLE public.users RENAME COLUMN "email" TO "email_address";
"##;
    let nodes = extract_file("migrations/002_rename.sql", src);
    let cols: Vec<(&str, &str)> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .map(|n| (n.name.as_str(), n.shape.as_str()))
        .collect();
    assert!(
        cols.contains(&("users.email", "dropped")),
        "old quoted column should be dropped: {cols:?}"
    );
    assert!(
        cols.contains(&("users.email_address", "present")),
        "new quoted column should be present: {cols:?}"
    );
}

#[test]
fn sql_create_table_column_lines_are_individual() {
    let src = r##"
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  email TEXT NOT NULL,
  name TEXT
);
"##;
    let nodes = extract_file("migrations/003_users.sql", src);
    let line = |name: &str| {
        nodes
            .iter()
            .find(|n| n.kind == NodeKind::Column && n.name == name)
            .map(|n| n.line)
    };
    assert_eq!(line("users.id"), Some(3));
    assert_eq!(line("users.email"), Some(4));
    assert_eq!(line("users.name"), Some(5));
}

// ---------------------------------------------------------------------------
// Protobuf schema extractor
// ---------------------------------------------------------------------------

fn proto_field<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing Protobuf node `{name}`; got: {:?}",
                nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
            )
        })
}

#[test]
fn proto_scalar_types_map_to_canonical_ir() {
    let src = r##"
syntax = "proto3";
package demo;

message User {
  string id = 1;
  bytes avatar = 2;
  bool active = 3;
  int32 age = 4;
  int64 score = 5;
  uint32 levels = 6;
  uint64 views = 7;
  sint32 delta = 8;
  sint64 big = 9;
  fixed32 f32 = 10;
  fixed64 f64 = 11;
  float ratio = 12;
  double precise = 13;
}
"##;
    let nodes = extract_file("proto/user.proto", src);
    assert_eq!(proto_field(&nodes, "User").shape, "message");
    for (field, detail) in [
        ("User.id", "string"),
        ("User.avatar", "string"),
        ("User.active", "boolean"),
        ("User.age", "number"),
        ("User.score", "number"),
        ("User.levels", "number"),
        ("User.views", "number"),
        ("User.delta", "number"),
        ("User.big", "number"),
        ("User.f32", "number"),
        ("User.f64", "number"),
        ("User.ratio", "number"),
        ("User.precise", "number"),
    ] {
        assert_eq!(proto_field(&nodes, field).detail, detail, "field {field}");
    }
    assert!(nodes.iter().all(|n| n.lang == "proto"));
}

#[test]
fn proto2_required_optional_and_repeated_labels() {
    let src = r##"
syntax = "proto2";
message Legacy {
  required string id = 1;
  optional string nickname = 2;
  repeated string tags = 3;
}
"##;
    let nodes = extract_file("legacy.proto", src);
    assert_eq!(proto_field(&nodes, "Legacy.id").detail, "string");
    assert_eq!(
        proto_field(&nodes, "Legacy.nickname").detail,
        "string | null"
    );
    assert_eq!(proto_field(&nodes, "Legacy.tags").detail, "unknown[]");
}

#[test]
fn proto_repeated_custom_types_become_arrays() {
    let src = r##"
syntax = "proto3";
message Order {
  repeated Line lines = 1;
  repeated Status statuses = 2;
}
"##;
    let nodes = extract_file("order.proto", src);
    assert_eq!(proto_field(&nodes, "Order.lines").detail, "Line[]");
    assert_eq!(proto_field(&nodes, "Order.statuses").detail, "Status[]");
}

#[test]
fn proto_map_fields_extract_as_objects() {
    let src = r##"
syntax = "proto3";
message Metrics {
  map<string, int64> counters = 1;
  map<string, Line> lines = 2;
  map<int32, bool> flags = 3 [deprecated = true];
}
"##;
    let nodes = extract_file("metrics.proto", src);
    assert_eq!(proto_field(&nodes, "Metrics.counters").detail, "object");
    assert_eq!(proto_field(&nodes, "Metrics.lines").detail, "object");
    assert_eq!(proto_field(&nodes, "Metrics.flags").detail, "object");
}

#[test]
fn proto_nested_messages_are_qualified() {
    let src = r##"
syntax = "proto3";
message Outer {
  message Inner {
    string value = 1;
  }
  message Deeper {
    message Leaf {
      bool ok = 1;
    }
  }
  Inner inner = 1;
}
"##;
    let nodes = extract_file("nested.proto", src);
    assert_eq!(proto_field(&nodes, "Outer").shape, "message");
    assert_eq!(proto_field(&nodes, "Outer.Inner").shape, "message");
    assert_eq!(proto_field(&nodes, "Outer.Inner.value").detail, "string");
    assert_eq!(proto_field(&nodes, "Outer.inner").detail, "Inner");
    assert_eq!(proto_field(&nodes, "Outer.Deeper.Leaf").shape, "message");
    assert_eq!(
        proto_field(&nodes, "Outer.Deeper.Leaf.ok").detail,
        "boolean"
    );
}

#[test]
fn proto_enums_and_enum_references() {
    let src = r##"
syntax = "proto3";
enum Status {
  UNKNOWN = 0;
  ACTIVE = 1;
  BANNED = 2;
}
message User {
  Status status = 1;
}
"##;
    let nodes = extract_file("status.proto", src);
    let status = proto_field(&nodes, "Status");
    assert_eq!(status.shape, "enum");
    assert_eq!(status.detail, "UNKNOWN|ACTIVE|BANNED");
    assert_eq!(proto_field(&nodes, "Status.ACTIVE").detail, "enum_value");
    assert_eq!(proto_field(&nodes, "User.status").detail, "Status");
}

#[test]
fn proto_nested_enum_is_qualified() {
    let src = r##"
syntax = "proto3";
message User {
  enum Role {
    ADMIN = 0;
    USER = 1;
  }
  Role role = 1;
}
"##;
    let nodes = extract_file("nested_enum.proto", src);
    assert_eq!(proto_field(&nodes, "User.Role").shape, "enum");
    assert_eq!(proto_field(&nodes, "User.Role").detail, "ADMIN|USER");
    assert_eq!(proto_field(&nodes, "User.Role.USER").detail, "enum_value");
    assert_eq!(proto_field(&nodes, "User.role").detail, "Role");
}

#[test]
fn proto_oneof_groups_and_members() {
    let src = r##"
syntax = "proto3";
message Contact {
  oneof channel {
    option (custom.option) = true;
    string email = 1;
    string phone = 2;
    reserved 3;
  }
}
"##;
    let nodes = extract_file("oneof.proto", src);
    let group = proto_field(&nodes, "Contact.channel");
    assert_eq!(group.shape, "oneof");
    assert_eq!(group.detail, "email|phone");
    assert_eq!(proto_field(&nodes, "Contact.email").detail, "string | null");
    assert_eq!(proto_field(&nodes, "Contact.phone").detail, "string | null");
    assert!(!nodes.iter().any(|n| n.name.contains("custom")));
}

#[test]
fn proto_comments_are_ignored() {
    let src = r##"
// message Fake { string id = 1; }
/* message AlsoFake { string id = 1; } */
syntax = "proto3";
message Real {
  string id = 1; // string not_a_field = 2;
  /* string hidden = 3; */
  string email = 4;
}
"##;
    let nodes = extract_file("comments.proto", src);
    let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains(&"Real.id"), "names: {names:?}");
    assert!(names.contains(&"Real.email"), "names: {names:?}");
    for leaked in ["Fake", "AlsoFake", "not_a_field", "hidden"] {
        assert!(
            !nodes.iter().any(|n| n.name.contains(leaked)),
            "`{leaked}` leaked into nodes: {names:?}"
        );
    }
}

#[test]
fn proto_seam_ignore_suppresses_fields() {
    let src = r##"
syntax = "proto3";
message User {
  string id = 1;
  string password_hash = 2; // seam-ignore
  // seam-ignore
  string token = 3;
  string email = 4;
}
"##;
    let nodes = extract_file("private.proto", src);
    assert!(nodes.iter().any(|n| n.name == "User.id"));
    assert!(nodes.iter().any(|n| n.name == "User.email"));
    assert!(
        !nodes.iter().any(|n| n.name == "User.password_hash"),
        "inline seam-ignore must suppress the field"
    );
    assert!(
        !nodes.iter().any(|n| n.name == "User.token"),
        "standalone seam-ignore must suppress the next line"
    );
}

#[test]
fn proto_well_known_types_map_to_canonical_ir() {
    let src = r##"
syntax = "proto3";
message Event {
  google.protobuf.Timestamp occurred_at = 1;
  google.protobuf.Struct payload = 2;
  google.protobuf.Any data = 3;
  google.protobuf.StringValue nickname = 4;
  google.protobuf.Int64Value count = 5;
  google.protobuf.BoolValue enabled = 6;
  google.protobuf.ListValue items = 7;
  google.protobuf.Duration elapsed = 8;
}
"##;
    let nodes = extract_file("well_known.proto", src);
    let detail = |name: &str| proto_field(&nodes, name).detail.as_str();
    assert_eq!(detail("Event.occurred_at"), "string");
    assert_eq!(detail("Event.payload"), "object");
    assert_eq!(detail("Event.data"), "object");
    assert_eq!(detail("Event.nickname"), "string");
    assert_eq!(detail("Event.count"), "number");
    assert_eq!(detail("Event.enabled"), "boolean");
    assert_eq!(detail("Event.items"), "unknown[]");
    assert_eq!(detail("Event.elapsed"), "string");
}

#[test]
fn proto_services_rpcs_and_imports_are_skipped() {
    let src = r##"
syntax = "proto3";
package shop.v1;
import "google/protobuf/timestamp.proto";
option go_package = "shop/v1";

service UserService {
  rpc GetUser(GetUserRequest) returns (User);
  rpc ListUsers(ListUsersRequest) returns (ListUsersResponse);
}

message User {
  string id = 1;
}
"##;
    let nodes = extract_file("service.proto", src);
    let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains(&"User"), "names: {names:?}");
    assert!(names.contains(&"User.id"), "names: {names:?}");
    for leaked in ["UserService", "GetUser", "ListUsers", "go_package"] {
        assert!(
            !nodes.iter().any(|n| n.name.contains(leaked)),
            "`{leaked}` leaked into nodes: {names:?}"
        );
    }
}

#[test]
fn proto_field_options_and_reserved_numbers_are_skipped() {
    let src = r##"
syntax = "proto3";
message User {
  optional string id = 1 [deprecated = true, json_name = "userId"];
  reserved 2, 3, 9 to 11;
  reserved "old_name";
  string email = 12 [json_name = "emailAddress"];
}
"##;
    let nodes = extract_file("options.proto", src);
    assert_eq!(proto_field(&nodes, "User.id").detail, "string | null");
    assert_eq!(proto_field(&nodes, "User.email").detail, "string");
    let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    for leaked in ["deprecated", "json_name", "reserved", "old_name"] {
        assert!(
            !nodes.iter().any(|n| n.name.contains(leaked)),
            "`{leaked}` leaked into nodes: {names:?}"
        );
    }
}

#[test]
fn proto_package_qualified_type_references_are_preserved() {
    let src = r##"
syntax = "proto3";
message Order {
  billing.Address address = 1;
  .other.Customer customer = 2;
  repeated billing.Line lines = 3;
}
"##;
    let nodes = extract_file("qualified.proto", src);
    assert_eq!(
        proto_field(&nodes, "Order.address").detail,
        "billing.Address"
    );
    assert_eq!(
        proto_field(&nodes, "Order.customer").detail,
        "other.Customer"
    );
    assert_eq!(proto_field(&nodes, "Order.lines").detail, "billing.Line[]");
}

#[test]
fn proto_empty_and_malformed_input_does_not_panic() {
    assert!(extract_file("empty.proto", "").is_empty());
    let nodes = extract_file("broken.proto", "message { string = ; }");
    assert!(nodes.iter().all(|n| n.kind == NodeKind::JsonField));
}

#[test]
fn proto_message_and_enum_declarations_can_be_seam_ignored() {
    let src = r##"
syntax = "proto3";
// seam-ignore
message InternalOnly {
  string secret = 1;
}
message Public {
  string id = 1;
}
"##;
    let nodes = extract_file("ignored_decl.proto", src);
    assert!(
        !nodes.iter().any(|n| n.name == "InternalOnly"),
        "seam-ignore must suppress the message declaration"
    );
    assert!(nodes.iter().any(|n| n.name == "Public"));
}

#[test]
fn proto_remaining_well_known_wrappers_are_canonical() {
    let src = r##"
syntax = "proto3";
message Wrapped {
  google.protobuf.DoubleValue ratio = 1;
  google.protobuf.FloatValue weight = 2;
  google.protobuf.UInt32Value count = 3;
  google.protobuf.UInt64Value total = 4;
  google.protobuf.BytesValue blob = 5;
  google.protobuf.FieldMask mask = 6;
  google.protobuf.Value dynamic = 7;
  repeated google.protobuf.Timestamp times = 8;
}
"##;
    let nodes = extract_file("wrappers.proto", src);
    for (field, detail) in [
        ("Wrapped.ratio", "number"),
        ("Wrapped.weight", "number"),
        ("Wrapped.count", "number"),
        ("Wrapped.total", "number"),
        ("Wrapped.blob", "string"),
        ("Wrapped.mask", "string"),
        ("Wrapped.dynamic", "object"),
        ("Wrapped.times", "unknown[]"),
    ] {
        assert_eq!(proto_field(&nodes, field).detail, detail, "field {field}");
    }
}

#[test]
fn proto_sfixed_and_repeated_scalars_are_canonical() {
    let src = r##"
syntax = "proto3";
message Numbers {
  sfixed32 a = 1;
  sfixed64 b = 2;
  repeated string tags = 3;
  repeated int32 ids = 4;
  repeated bool flags = 5;
  repeated bytes chunks = 6;
  repeated double scores = 7;
}
"##;
    let nodes = extract_file("numbers.proto", src);
    assert_eq!(proto_field(&nodes, "Numbers.a").detail, "number");
    assert_eq!(proto_field(&nodes, "Numbers.b").detail, "number");
    for field in [
        "Numbers.tags",
        "Numbers.ids",
        "Numbers.flags",
        "Numbers.chunks",
        "Numbers.scores",
    ] {
        assert_eq!(
            proto_field(&nodes, field).detail,
            "unknown[]",
            "field {field}"
        );
    }
}

#[test]
fn proto_nested_message_with_map_enum_and_repeated_inner() {
    let src = r##"
syntax = "proto3";
message Catalog {
  message Product {
    map<string, ProductVariant> variants = 1;
    repeated Image images = 2;
    enum Availability {
      IN_STOCK = 0;
      SOLD_OUT = 1;
    }
    Availability availability = 3;
  }
  repeated Product products = 1;
}
"##;
    let nodes = extract_file("catalog.proto", src);
    assert_eq!(proto_field(&nodes, "Catalog.Product").shape, "message");
    assert_eq!(
        proto_field(&nodes, "Catalog.Product.variants").detail,
        "object"
    );
    assert_eq!(
        proto_field(&nodes, "Catalog.Product.images").detail,
        "Image[]"
    );
    assert_eq!(
        proto_field(&nodes, "Catalog.Product.Availability").shape,
        "enum"
    );
    assert_eq!(
        proto_field(&nodes, "Catalog.Product.availability").detail,
        "Availability"
    );
    assert_eq!(proto_field(&nodes, "Catalog.products").detail, "Product[]");
}

#[test]
fn proto2_groups_extensions_and_extend_blocks_are_skipped() {
    let src = r##"
syntax = "proto2";
package legacy;
import "dep.proto";

extend Foo {
  optional string extra = 100;
}

message Legacy {
  extensions 100 to 199;
  optional group Details = 1 {
    required string note = 2;
  }
  required string id = 3;
}
"##;
    let nodes = extract_file("legacy2.proto", src);
    let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains(&"Legacy.id"), "names: {names:?}");
    assert_eq!(proto_field(&nodes, "Legacy.id").detail, "string");
    for leaked in ["Foo", "extra", "Details", "note", "extensions"] {
        assert!(
            !nodes.iter().any(|n| n.name.contains(leaked)),
            "`{leaked}` leaked into nodes: {names:?}"
        );
    }
}

#[test]
fn proto_enum_values_support_seam_ignore() {
    let src = r##"
syntax = "proto3";
enum Visibility {
  PUBLIC = 0;
  INTERNAL = 1; // seam-ignore
  // seam-ignore
  HIDDEN = 2;
  ARCHIVED = 3;
}
"##;
    let nodes = extract_file("visibility.proto", src);
    assert_eq!(
        proto_field(&nodes, "Visibility").detail,
        "PUBLIC|INTERNAL|HIDDEN|ARCHIVED"
    );
    assert!(nodes.iter().any(|n| n.name == "Visibility.PUBLIC"));
    assert!(nodes.iter().any(|n| n.name == "Visibility.ARCHIVED"));
    assert!(!nodes.iter().any(|n| n.name == "Visibility.INTERNAL"));
    assert!(!nodes.iter().any(|n| n.name == "Visibility.HIDDEN"));
}

#[test]
fn proto_oneof_seam_ignore_and_line_numbers() {
    let src = r##"
syntax = "proto3";
message Contact {
  oneof channel { // seam-ignore
    string email = 1;
    string phone = 2;
  }
  string id = 3;
}
"##;
    let nodes = extract_file("oneof_ignored.proto", src);
    assert!(!nodes.iter().any(|n| n.name == "Contact.channel"));
    assert_eq!(
        proto_field(&nodes, "Contact.email").line,
        5,
        "oneof members keep individual lines"
    );
    assert_eq!(proto_field(&nodes, "Contact.id").line, 8);
}

#[test]
fn proto_truncated_blocks_do_not_leak_or_panic() {
    let src = r##"
syntax = "proto3";
message Broken {
  string id = 1;
  oneof partial {
    string a = 2;
message Nested {
  enum E {
    A = 0;
"##;
    let nodes = extract_file("truncated.proto", src);
    assert!(nodes.iter().any(|n| n.name == "Broken.id"));
    assert!(
        nodes.iter().all(|n| n.kind == NodeKind::JsonField),
        "malformed input must only produce JSON contract nodes"
    );
    assert!(
        nodes.iter().any(|n| n.name.ends_with("Nested")),
        "nested message before EOF is still indexed: {:?}",
        nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// Zod / Valibot runtime schema extractor
// ---------------------------------------------------------------------------

fn runtime_field<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing runtime schema node `{name}`; got: {:?}",
                nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
            )
        })
}

fn assert_absent(nodes: &[seam_core::ir::ContractNode], name: &str) {
    assert!(
        !nodes.iter().any(|n| n.name == name),
        "`{name}` should not be extracted; got: {:?}",
        nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
}

#[test]
fn zod_object_scalars_are_extracted() {
    let src = r##"
export const UserSchema = z.object({
  id: z.string(),
  age: z.number(),
  active: z.boolean(),
  big: z.bigint(),
  born: z.date(),
  uid: z.uuid(),
  nickname: z.string().optional(),
});
"##;
    let nodes = extract_file("web/user-schema.ts", src);
    let schema = runtime_field(&nodes, "UserSchema");
    assert_eq!(schema.shape, "zod");
    assert_eq!(runtime_field(&nodes, "UserSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "UserSchema.age").detail, "number");
    assert_eq!(runtime_field(&nodes, "UserSchema.active").detail, "boolean");
    assert_eq!(runtime_field(&nodes, "UserSchema.big").detail, "number");
    assert_eq!(runtime_field(&nodes, "UserSchema.born").detail, "string");
    assert_eq!(runtime_field(&nodes, "UserSchema.uid").detail, "string");
    assert_eq!(
        runtime_field(&nodes, "UserSchema.nickname").detail,
        "string | null"
    );
}

#[test]
fn zod_optional_nullable_nullish_and_default() {
    let src = r##"
const ItemSchema = z.object({
  optional: z.string().optional(),
  nullable: z.number().nullable(),
  nullish: z.boolean().nullish(),
  defaulted: z.string().default("x"),
  combo: z.string().nullable().optional(),
});
"##;
    let nodes = extract_file("item-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "ItemSchema.optional").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&nodes, "ItemSchema.nullable").detail,
        "number | null"
    );
    assert_eq!(
        runtime_field(&nodes, "ItemSchema.nullish").detail,
        "boolean | null"
    );
    assert_eq!(
        runtime_field(&nodes, "ItemSchema.defaulted").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&nodes, "ItemSchema.combo").detail,
        "string | null",
        "nullable + optional must not duplicate the null suffix"
    );
}

#[test]
fn zod_arrays_and_chained_array_modifier() {
    let src = r##"
const CollectionSchema = z.object({
  tags: z.array(z.string()),
  matrix: z.array(z.array(z.number())),
  chained: z.string().array(),
});
"##;
    let nodes = extract_file("collection-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "CollectionSchema.tags").detail,
        "unknown[]"
    );
    assert_eq!(
        runtime_field(&nodes, "CollectionSchema.matrix").detail,
        "unknown[]"
    );
    assert_eq!(
        runtime_field(&nodes, "CollectionSchema.chained").detail,
        "unknown[]"
    );
}

#[test]
fn zod_enum_and_native_enum() {
    let src = r##"
enum Status {
  Pending,
  Paid,
}

const PayloadSchema = z.object({
  status: z.enum(["pending", "paid"]),
  nativeStatus: z.nativeEnum(Status),
});
"##;
    let nodes = extract_file("payload-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "PayloadSchema.status").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&nodes, "PayloadSchema.nativeStatus").detail,
        "string"
    );
}

#[test]
fn zod_iso_datetime_date_and_uuid() {
    let src = r##"
const EventSchema = z.object({
  createdAt: z.iso.datetime(),
  day: z.iso.date(),
  at: z.iso.time(),
  identifier: z.uuid(),
});
"##;
    let nodes = extract_file("event-schema.ts", src);
    for field in [
        "EventSchema.createdAt",
        "EventSchema.day",
        "EventSchema.at",
        "EventSchema.identifier",
    ] {
        assert_eq!(runtime_field(&nodes, field).detail, "string", "{field}");
    }
}

#[test]
fn zod_string_variants_and_coercion() {
    let src = r##"
const MixedSchema = z.object({
  email: z.string().email(),
  link: z.string().url(),
  legacyUuid: z.string().uuid(),
  literal: z.literal("fixed"),
  numberish: z.coerce.number(),
  boolish: z.coerce.boolean(),
});
"##;
    let nodes = extract_file("mixed-schema.ts", src);
    for field in [
        "MixedSchema.email",
        "MixedSchema.link",
        "MixedSchema.legacyUuid",
        "MixedSchema.literal",
    ] {
        assert_eq!(runtime_field(&nodes, field).detail, "string", "{field}");
    }
    assert_eq!(
        runtime_field(&nodes, "MixedSchema.numberish").detail,
        "number"
    );
    assert_eq!(
        runtime_field(&nodes, "MixedSchema.boolish").detail,
        "boolean"
    );
}

#[test]
fn zod_extend_merges_fields() {
    let src = r##"
export const UserSchema = z.object({
  id: z.string(),
}).extend({
  email: z.string(),
  age: z.number().optional(),
});
"##;
    let nodes = extract_file("user-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "UserSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "UserSchema.email").detail, "string");
    assert_eq!(
        runtime_field(&nodes, "UserSchema.age").detail,
        "number | null"
    );
}

#[test]
fn zod_pick_and_omit_filter_fields() {
    let src = r##"
const PublicSchema = z.object({
  id: z.string(),
  email: z.string(),
  secret: z.string(),
}).pick({ id: true, email: true });

const RedactedSchema = z.object({
  id: z.string(),
  secret: z.string(),
}).omit({ secret: true });
"##;
    let nodes = extract_file("filtered-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "PublicSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "PublicSchema.email").detail, "string");
    assert_absent(&nodes, "PublicSchema.secret");
    assert_eq!(runtime_field(&nodes, "RedactedSchema.id").detail, "string");
    assert_absent(&nodes, "RedactedSchema.secret");
}

#[test]
fn zod_chain_extend_then_pick() {
    let src = r##"
export const SummarySchema = z.object({
  id: z.string(),
}).extend({
  email: z.string(),
}).pick({ email: true });
"##;
    let nodes = extract_file("summary-schema.ts", src);
    assert_absent(&nodes, "SummarySchema.id");
    assert_eq!(
        runtime_field(&nodes, "SummarySchema.email").detail,
        "string"
    );
}

#[test]
fn zod_nested_objects_and_array_objects_become_canonical() {
    let src = r##"
const OrderSchema = z.object({
  address: z.object({ city: z.string() }),
  lines: z.array(z.object({ sku: z.string(), qty: z.number() })),
});
"##;
    let nodes = extract_file("order-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "OrderSchema.address").detail,
        "object"
    );
    assert_eq!(
        runtime_field(&nodes, "OrderSchema.lines").detail,
        "unknown[]"
    );
}

#[test]
fn zod_strict_and_passthrough_chains_keep_fields() {
    let src = r##"
const StrictSchema = z.object({ id: z.string() }).strict();
const LooseSchema = z.object({ id: z.string() }).passthrough();
"##;
    let nodes = extract_file("strict-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "StrictSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "LooseSchema.id").detail, "string");
}

#[test]
fn zod_merge_inline_and_referenced_schemas() {
    let src = r##"
const BaseSchema = z.object({
  id: z.string(),
  name: z.string(),
});

const ExtendedSchema = z.object({
  id: z.string(),
}).merge(z.object({
  email: z.string(),
  age: z.number().optional(),
}));

const ReferencedSchema = z.object({
  name: z.number(),
}).merge(BaseSchema);
"##;
    let nodes = extract_file("merge-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "ExtendedSchema.id").detail, "string");
    assert_eq!(
        runtime_field(&nodes, "ExtendedSchema.email").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&nodes, "ExtendedSchema.age").detail,
        "number | null"
    );
    assert_eq!(
        runtime_field(&nodes, "ReferencedSchema.id").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&nodes, "ReferencedSchema.name").detail,
        "string",
        "merge overrides colliding fields with the right-hand schema"
    );
}

#[test]
fn zod_partial_marks_all_fields_optional() {
    let src = r##"
export const PartialUserSchema = z.object({
  id: z.string(),
  email: z.string(),
  age: z.number().nullable(),
}).extend({
  role: z.enum(["admin", "user"]),
}).partial();
"##;
    let nodes = extract_file("partial-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "PartialUserSchema.id").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&nodes, "PartialUserSchema.email").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&nodes, "PartialUserSchema.age").detail,
        "number | null",
        "existing nullable suffix must not be duplicated"
    );
    assert_eq!(
        runtime_field(&nodes, "PartialUserSchema.role").detail,
        "string | null"
    );
}

#[test]
fn zod_deeply_nested_chained_modifiers() {
    let src = r##"
const DeepSchema = z.object({
  profile: z.object({
    name: z.string().min(1).optional().nullable(),
    tags: z.array(z.string().optional()).default([]).nullable(),
  }).partial(),
  nested: z.array(z.object({ id: z.uuid() })).optional(),
  status: z.enum(["new", "done"]).nullable().default("new"),
}).partial();
"##;
    let nodes = extract_file("deep-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "DeepSchema.profile").detail,
        "object | null"
    );
    assert_eq!(
        runtime_field(&nodes, "DeepSchema.nested").detail,
        "unknown[] | null"
    );
    assert_eq!(
        runtime_field(&nodes, "DeepSchema.status").detail,
        "string | null"
    );
    assert_absent(&nodes, "DeepSchema.name");
    assert_absent(&nodes, "DeepSchema.tags");
}

#[test]
fn valibot_nested_object_and_pipe_chains() {
    let src = r##"
const ProfileSchema = v.object({
  address: v.object({ city: v.string() }),
  lines: v.pipe(v.array(v.object({ sku: v.string() })), v.minLength(1)),
  nickname: v.pipe(v.optional(v.string())),
  aliased: v.nullable(v.pipe(v.string(), v.trim())),
});
"##;
    let nodes = extract_file("profile-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "ProfileSchema.address").detail,
        "object"
    );
    assert_eq!(
        runtime_field(&nodes, "ProfileSchema.lines").detail,
        "unknown[]"
    );
    assert_eq!(
        runtime_field(&nodes, "ProfileSchema.nickname").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&nodes, "ProfileSchema.aliased").detail,
        "string | null"
    );
}

#[test]
fn valibot_chained_partial_pick_and_omit() {
    let src = r##"
const CombinedSchema = v.omit(
  v.partial(
    v.pick(
      v.object({
        id: v.string(),
        email: v.string(),
        secret: v.string(),
      }),
      ["id", "email"],
    ),
  ),
  ["email"],
);
"##;
    let nodes = extract_file("combined-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "CombinedSchema.id").detail,
        "string | null"
    );
    assert_absent(&nodes, "CombinedSchema.email");
    assert_absent(&nodes, "CombinedSchema.secret");
}

#[test]
fn valibot_object_scalars_are_extracted() {
    let src = r##"
const UserSchema = v.object({
  id: v.string(),
  age: v.number(),
  active: v.boolean(),
  big: v.bigint(),
  born: v.date(),
});
"##;
    let nodes = extract_file("web/user-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "UserSchema").shape, "valibot");
    assert_eq!(runtime_field(&nodes, "UserSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "UserSchema.age").detail, "number");
    assert_eq!(runtime_field(&nodes, "UserSchema.active").detail, "boolean");
    assert_eq!(runtime_field(&nodes, "UserSchema.big").detail, "number");
    assert_eq!(runtime_field(&nodes, "UserSchema.born").detail, "string");
}

#[test]
fn valibot_optional_variants_add_nullability() {
    let src = r##"
const PayloadSchema = v.object({
  optional: v.optional(v.string()),
  nullable: v.nullable(v.number()),
  nullish: v.nullish(v.boolean()),
  undefinedable: v.undefinedable(v.string()),
});
"##;
    let nodes = extract_file("payload-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "PayloadSchema.optional").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&nodes, "PayloadSchema.nullable").detail,
        "number | null"
    );
    assert_eq!(
        runtime_field(&nodes, "PayloadSchema.nullish").detail,
        "boolean | null"
    );
    assert_eq!(
        runtime_field(&nodes, "PayloadSchema.undefinedable").detail,
        "string | null"
    );
}

#[test]
fn valibot_array_picklist_and_enum() {
    let src = r##"
const DataSchema = v.object({
  tags: v.array(v.string()),
  status: v.picklist(["pending", "paid"]),
  nativeStatus: v.enum(Status),
});
"##;
    let nodes = extract_file("data-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "DataSchema.tags").detail, "unknown[]");
    assert_eq!(runtime_field(&nodes, "DataSchema.status").detail, "string");
    assert_eq!(
        runtime_field(&nodes, "DataSchema.nativeStatus").detail,
        "string"
    );
}

#[test]
fn valibot_pipe_modifiers() {
    let src = r##"
const ConfigSchema = v.object({
  email: v.pipe(v.string(), v.email()),
  count: v.pipe(v.number(), v.minValue(0)),
  maybe: v.pipe(v.string(), v.optional()),
  tags: v.pipe(v.array(v.string()), v.minLength(1)),
});
"##;
    let nodes = extract_file("config-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "ConfigSchema.email").detail, "string");
    assert_eq!(runtime_field(&nodes, "ConfigSchema.count").detail, "number");
    assert_eq!(
        runtime_field(&nodes, "ConfigSchema.maybe").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&nodes, "ConfigSchema.tags").detail,
        "unknown[]"
    );
}

#[test]
fn valibot_strict_and_loose_objects() {
    let src = r##"
const StrictSchema = v.strictObject({
  id: v.string(),
});

const LooseSchema = v.looseObject({
  id: v.string(),
  extra: v.optional(v.boolean()),
});
"##;
    let nodes = extract_file("strict-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "StrictSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "LooseSchema.id").detail, "string");
    assert_eq!(
        runtime_field(&nodes, "LooseSchema.extra").detail,
        "boolean | null"
    );
}

#[test]
fn valibot_partial_marks_all_fields_optional() {
    let src = r##"
const PartialUserSchema = v.partial(v.object({
  id: v.string(),
  email: v.string(),
}));
"##;
    let nodes = extract_file("partial-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "PartialUserSchema.id").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&nodes, "PartialUserSchema.email").detail,
        "string | null"
    );
}

#[test]
fn valibot_pick_and_omit_filter_fields() {
    let src = r##"
const PickedSchema = v.pick(v.object({
  id: v.string(),
  secret: v.string(),
}), ["id"]);

const OmittedSchema = v.omit(v.object({
  id: v.string(),
  secret: v.string(),
}), ["secret"]);
"##;
    let nodes = extract_file("filtered-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "PickedSchema.id").detail, "string");
    assert_absent(&nodes, "PickedSchema.secret");
    assert_eq!(runtime_field(&nodes, "OmittedSchema.id").detail, "string");
    assert_absent(&nodes, "OmittedSchema.secret");
}

#[test]
fn mixed_interface_and_runtime_schemas_are_both_extracted() {
    let src = r##"
export interface UserDTO {
  id: string;
  email: string;
}

export const UserSchema = z.object({
  id: z.string(),
  email: z.string(),
});

export const UserInputSchema = v.object({
  id: v.string(),
  email: v.string(),
});
"##;
    let nodes = extract_file("web/user.ts", src);
    assert_eq!(runtime_field(&nodes, "UserDTO").shape, "interface");
    assert_eq!(runtime_field(&nodes, "UserDTO.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "UserSchema").shape, "zod");
    assert_eq!(runtime_field(&nodes, "UserSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "UserInputSchema").shape, "valibot");
    assert_eq!(runtime_field(&nodes, "UserInputSchema.id").detail, "string");
}

#[test]
fn runtime_schema_seam_ignore_suppresses_fields() {
    let src = r##"
const UserSchema = z.object({
  id: z.string(),
  passwordHash: z.string(), // seam-ignore
  // seam-ignore
  token: z.string(),
  email: z.string(),
});
"##;
    let nodes = extract_file("web/private-schema.ts", src);
    assert!(nodes.iter().any(|n| n.name == "UserSchema.id"));
    assert!(nodes.iter().any(|n| n.name == "UserSchema.email"));
    assert_absent(&nodes, "UserSchema.passwordHash");
    assert_absent(&nodes, "UserSchema.token");
}

#[test]
fn runtime_schema_field_line_numbers_are_individual() {
    let src = r##"
export const UserSchema = z.object({
  id: z.string(),
  email: z.string(),
});
"##;
    let nodes = extract_file("web/user-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "UserSchema").line, 2);
    assert_eq!(runtime_field(&nodes, "UserSchema.id").line, 3);
    assert_eq!(runtime_field(&nodes, "UserSchema.email").line, 4);
}

#[test]
fn runtime_schema_comments_inside_object_are_skipped() {
    let src = r##"
const UserSchema = z.object({
  // primary key
  id: z.string(),
  /* legacy field */ email: z.string(),
});
"##;
    let nodes = extract_file("web/commented-schema.ts", src);
    assert_eq!(runtime_field(&nodes, "UserSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "UserSchema.email").detail, "string");
    assert!(
        !nodes.iter().any(|n| n.name.contains("primary")),
        "comments must not become schema fields"
    );
}

#[test]
fn runtime_schema_plain_identifier_references_are_preserved() {
    let src = r##"
const AddressSchema = z.object({ city: z.string() });
const UserSchema = z.object({
  address: AddressSchema,
  tags: z.array(AddressSchema),
});
"##;
    let nodes = extract_file("web/ref-schema.ts", src);
    assert_eq!(
        runtime_field(&nodes, "UserSchema.address").detail,
        "AddressSchema"
    );
    assert_eq!(runtime_field(&nodes, "UserSchema.tags").detail, "unknown[]");
}

#[test]
fn non_schema_declarations_are_ignored() {
    let src = r##"
export const total = items.length;
const handler = () => 1;
const config = { retries: 3 };
"##;
    let nodes = extract_file("web/plain.ts", src);
    assert!(
        nodes
            .iter()
            .all(|n| n.shape != "zod" && n.shape != "valibot"),
        "ordinary const declarations must not become runtime schemas"
    );
}

#[test]
fn multi_format_fixture_verifies_clean_and_detects_type_mismatch() {
    use seam_core::diff;
    use seam_core::ir::MismatchKind;

    let proto = include_str!("../../../examples/multi-format-contracts/proto/orders.proto");
    let ts = include_str!("../../../examples/multi-format-contracts/web/order-schemas.ts");
    let verify_pair = |ts_src: &str| {
        let mut nodes = extract_file("proto/orders.proto", proto);
        nodes.extend(extract_file("web/order-schemas.ts", ts_src));
        diff::verify(&nodes)
    };

    let baseline = verify_pair(ts);
    assert!(
        baseline.is_empty(),
        "aligned Protobuf/Zod/Valibot fields must not produce mismatches: {baseline:#?}"
    );

    let mismatched_ts = ts.replacen("quantity: z.number(),", "quantity: z.string(),", 1);
    assert_ne!(mismatched_ts, ts, "test mutation must apply");
    let mismatches = verify_pair(&mismatched_ts);
    assert!(
        mismatches.iter().any(|m| {
            m.kind == MismatchKind::TypeMismatch && m.message.contains("OrderLineSchema.quantity")
        }),
        "expected TYPE_MISMATCH for OrderLineSchema.quantity, got: {mismatches:#?}"
    );
}

#[test]
fn multi_format_fixture_extracts_proto_zod_and_valibot() {
    let proto = include_str!("../../../examples/multi-format-contracts/proto/orders.proto");
    let proto_nodes = extract_file("proto/orders.proto", proto);
    assert_eq!(proto_field(&proto_nodes, "Order").shape, "message");
    assert_eq!(proto_field(&proto_nodes, "Order.id").detail, "string");
    assert_eq!(
        proto_field(&proto_nodes, "Order.status").detail,
        "OrderStatus"
    );
    assert_eq!(
        proto_field(&proto_nodes, "Order.lines").detail,
        "OrderLine[]"
    );
    assert_eq!(proto_field(&proto_nodes, "Order.metadata").detail, "object");
    assert_eq!(
        proto_field(&proto_nodes, "Order.created_at").detail,
        "string"
    );
    assert_eq!(
        proto_field(&proto_nodes, "Order.shipping_address").detail,
        "Address"
    );
    assert_eq!(
        proto_field(&proto_nodes, "Order.payment").detail,
        "card_token|invoice_id"
    );
    assert_eq!(
        proto_field(&proto_nodes, "Order.card_token").detail,
        "string | null"
    );
    assert_eq!(
        proto_field(&proto_nodes, "Order.coupon_code").detail,
        "string | null"
    );
    assert_absent(&proto_nodes, "Order.fraud_fingerprint");
    assert_eq!(
        proto_field(&proto_nodes, "OrderStatus").detail,
        "ORDER_STATUS_UNSPECIFIED|PENDING|PAID|SHIPPED"
    );

    let ts = include_str!("../../../examples/multi-format-contracts/web/order-schemas.ts");
    let ts_nodes = extract_file("web/order-schemas.ts", ts);
    assert_eq!(runtime_field(&ts_nodes, "OrderSchema").shape, "zod");
    assert_eq!(runtime_field(&ts_nodes, "OrderSchema.id").detail, "string");
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSchema.customerEmail").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSchema.status").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSchema.lines").detail,
        "unknown[]"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSchema.metadata").detail,
        "object"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSchema.createdAt").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSchema.shippingAddress").detail,
        "object"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSchema.couponCode").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSchema.trackingUrl").detail,
        "string | null"
    );
    assert_absent(&ts_nodes, "OrderSchema.fraudFingerprint");

    assert_eq!(
        runtime_field(&ts_nodes, "CreateOrderInputSchema").shape,
        "valibot"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "CreateOrderInputSchema.customerEmail").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "CreateOrderInputSchema.lines").detail,
        "unknown[]"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "CreateOrderInputSchema.couponCode").detail,
        "string | null"
    );

    assert_eq!(
        runtime_field(&ts_nodes, "OrderSummarySchema").shape,
        "valibot"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSummarySchema.id").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "OrderSummarySchema.status").detail,
        "string"
    );
    assert_absent(&ts_nodes, "OrderSummarySchema.fraudFingerprint");
}

// ---------------------------------------------------------------------------
// Drizzle ORM & Kysely database schema extractor
// ---------------------------------------------------------------------------

fn column_node<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::Column && n.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing column `{name}`; got: {:?}",
                nodes
                    .iter()
                    .filter(|n| n.kind == NodeKind::Column)
                    .map(|n| &n.name)
                    .collect::<Vec<_>>()
            )
        })
}

fn column_names(nodes: &[seam_core::ir::ContractNode]) -> Vec<&str> {
    nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.shape == "present")
        .map(|n| n.name.as_str())
        .collect()
}

#[test]
fn drizzle_pg_table_columns_and_canonical_types() {
    let src = r#"
import { pgTable, serial, integer, bigint, text, varchar, boolean, timestamp, uuid, jsonb, numeric } from "drizzle-orm/pg-core";

export const users = pgTable("users", {
  id: serial("id").primaryKey(),
  age: integer("age").notNull(),
  views: bigint("views", { mode: "number" }),
  name: text("name"),
  email: varchar("email", { length: 255 }).notNull(),
  active: boolean("active").default(true).notNull(),
  created_at: timestamp("created_at", { withTimezone: true }).defaultNow().notNull(),
  external_id: uuid("external_id").notNull(),
  metadata: jsonb("metadata").$type<Record<string, unknown>>(),
  price: numeric("price", { precision: 10, scale: 2 }).notNull(),
});
"#;
    let nodes = extract_file("db/schema.ts", src);
    assert_eq!(column_node(&nodes, "users.id").detail, "number");
    assert_eq!(column_node(&nodes, "users.age").detail, "number");
    assert_eq!(column_node(&nodes, "users.views").detail, "number | null");
    assert_eq!(column_node(&nodes, "users.name").detail, "string | null");
    assert_eq!(column_node(&nodes, "users.email").detail, "string");
    assert_eq!(column_node(&nodes, "users.active").detail, "boolean");
    assert_eq!(column_node(&nodes, "users.created_at").detail, "string");
    assert_eq!(column_node(&nodes, "users.external_id").detail, "string");
    assert_eq!(
        column_node(&nodes, "users.metadata").detail,
        "object | null"
    );
    assert_eq!(column_node(&nodes, "users.price").detail, "number");
}

#[test]
fn drizzle_column_defaults_not_null_and_primary_key() {
    let src = r#"
export const events = pgTable("events", {
  id: uuid("id").defaultRandom().primaryKey(),
  occurred_at: timestamp("occurred_at").defaultNow(),
  attempts: integer("attempts").default(0).notNull(),
  code: text("code").default("pending").notNull(),
});
"#;
    let nodes = extract_file("db/events.ts", src);
    assert_eq!(column_node(&nodes, "events.id").detail, "string");
    assert_eq!(
        column_node(&nodes, "events.occurred_at").detail,
        "string | null"
    );
    assert_eq!(column_node(&nodes, "events.attempts").detail, "number");
    assert_eq!(column_node(&nodes, "events.code").detail, "string");
}

#[test]
fn drizzle_mysql_table_columns() {
    let src = r#"
import { mysqlTable, serial, int, bigint, varchar, boolean, timestamp, json, decimal } from "drizzle-orm/mysql-core";

export const orders = mysqlTable("orders", {
  id: serial("id").primaryKey(),
  quantity: int("quantity").notNull(),
  total_cents: bigint("total_cents", { mode: "number" }).notNull(),
  customer_email: varchar("customer_email", { length: 320 }).notNull(),
  paid: boolean("paid").default(false).notNull(),
  placed_at: timestamp("placed_at").notNull(),
  payload: json("payload"),
  discount: decimal("discount", { precision: 8, scale: 2 }),
});
"#;
    let nodes = extract_file("db/mysql-schema.ts", src);
    assert_eq!(column_node(&nodes, "orders.id").detail, "number");
    assert_eq!(column_node(&nodes, "orders.quantity").detail, "number");
    assert_eq!(column_node(&nodes, "orders.total_cents").detail, "number");
    assert_eq!(
        column_node(&nodes, "orders.customer_email").detail,
        "string"
    );
    assert_eq!(column_node(&nodes, "orders.paid").detail, "boolean");
    assert_eq!(column_node(&nodes, "orders.placed_at").detail, "string");
    assert_eq!(
        column_node(&nodes, "orders.payload").detail,
        "object | null"
    );
    assert_eq!(
        column_node(&nodes, "orders.discount").detail,
        "number | null"
    );
}

#[test]
fn drizzle_sqlite_table_columns() {
    let src = r#"
import { sqliteTable, integer, text, blob } from "drizzle-orm/sqlite-core";

export const notes = sqliteTable("notes", {
  id: integer("id").primaryKey({ autoIncrement: true }),
  title: text("title").notNull(),
  body: text("body"),
  created_at: integer("created_at", { mode: "timestamp" }).notNull(),
  raw: blob("raw", { mode: "buffer" }),
});
"#;
    let nodes = extract_file("db/sqlite-schema.ts", src);
    assert_eq!(column_node(&nodes, "notes.id").detail, "number");
    assert_eq!(column_node(&nodes, "notes.title").detail, "string");
    assert_eq!(column_node(&nodes, "notes.body").detail, "string | null");
    assert_eq!(column_node(&nodes, "notes.created_at").detail, "number");
    assert_eq!(column_node(&nodes, "notes.raw").detail, "string | null");
}

#[test]
fn drizzle_explicit_column_name_overrides_object_key() {
    let src = r#"
export const profiles = pgTable("profiles", {
  userId: uuid("user_id").primaryKey(),
  displayName: varchar("display_name", { length: 100 }).notNull(),
  avatarUrl: text("avatar_url"),
});
"#;
    let nodes = extract_file("db/profiles.ts", src);
    assert!(column_names(&nodes).contains(&"profiles.user_id"));
    assert!(column_names(&nodes).contains(&"profiles.display_name"));
    assert!(column_names(&nodes).contains(&"profiles.avatar_url"));
    assert!(!column_names(&nodes).contains(&"profiles.userid"));
}

#[test]
fn drizzle_key_fallback_when_builder_has_no_name_arg() {
    let src = r#"
export const counters = pgTable("counters", {
  id: integer().primaryKey(),
  hits: bigint().notNull().default(0),
});
"#;
    let nodes = extract_file("db/counters.ts", src);
    assert_eq!(column_node(&nodes, "counters.id").detail, "number");
    assert_eq!(column_node(&nodes, "counters.hits").detail, "number");
}

#[test]
fn drizzle_references_unique_and_check_chains_keep_columns() {
    let src = r#"
export const orderLines = pgTable("order_lines", {
  id: serial("id").primaryKey(),
  order_id: uuid("order_id").notNull().references(() => orders.id, { onDelete: "cascade" }),
  sku: text("sku").notNull().unique(),
  quantity: integer("quantity").notNull().check(sql`quantity > 0`),
  discount: numeric("discount").notNull().default("0"),
});
"#;
    let nodes = extract_file("db/order-lines.ts", src);
    assert_eq!(column_node(&nodes, "order_lines.id").detail, "number");
    assert_eq!(column_node(&nodes, "order_lines.order_id").detail, "string");
    assert_eq!(column_node(&nodes, "order_lines.sku").detail, "string");
    assert_eq!(column_node(&nodes, "order_lines.quantity").detail, "number");
    assert_eq!(column_node(&nodes, "order_lines.discount").detail, "number");
}

#[test]
fn drizzle_array_columns_extract_as_arrays() {
    let src = r#"
export const posts = pgTable("posts", {
  id: serial("id").primaryKey(),
  tags: text("tags").array().notNull(),
  scores: integer("scores").array().default([]),
});
"#;
    let nodes = extract_file("db/posts.ts", src);
    assert_eq!(column_node(&nodes, "posts.tags").detail, "string[]");
    assert_eq!(
        column_node(&nodes, "posts.scores").detail,
        "number[] | null"
    );
}

#[test]
fn drizzle_pg_enum_extracts_name_and_values() {
    let src = r#"
export const orderStatusEnum = pgEnum("order_status", ["pending", "paid", "shipped"]);
"#;
    let nodes = extract_file("db/enums.ts", src);
    let e = runtime_field(&nodes, "order_status");
    assert_eq!(e.shape, "pgEnum");
    assert_eq!(e.detail, "pending|paid|shipped");
}

#[test]
fn drizzle_mysql_enum_extracts_values() {
    let src = r#"
export const roleEnum = mysqlEnum("role", ["admin", "editor", "viewer"]);
"#;
    let nodes = extract_file("db/mysql-enums.ts", src);
    let e = runtime_field(&nodes, "role");
    assert_eq!(e.shape, "pgEnum");
    assert_eq!(e.detail, "admin|editor|viewer");
}

#[test]
fn drizzle_pg_enum_supports_seam_ignore() {
    let src = r#"
// seam-ignore
export const internalEnum = pgEnum("internal_state", ["a", "b"]);
export const publicEnum = pgEnum("public_state", ["open", "closed"]);
"#;
    let nodes = extract_file("db/enums.ts", src);
    assert_absent(&nodes, "internal_state");
    assert_eq!(runtime_field(&nodes, "public_state").detail, "open|closed");
}

#[test]
fn drizzle_columns_support_seam_ignore() {
    let src = r#"
export const users = pgTable("users", {
  id: serial("id").primaryKey(),
  password_hash: text("password_hash").notNull(), // seam-ignore
  // seam-ignore
  internal_token: text("internal_token"),
  email: text("email").notNull(),
});
"#;
    let nodes = extract_file("db/users.ts", src);
    assert!(nodes.iter().any(|n| n.name == "users.id"));
    assert!(nodes.iter().any(|n| n.name == "users.email"));
    assert_absent(&nodes, "users.password_hash");
    assert_absent(&nodes, "users.internal_token");
}

#[test]
fn drizzle_table_third_arg_indexes_are_ignored() {
    let src = r#"
export const users = pgTable("users", {
  id: serial("id").primaryKey(),
  email: text("email").notNull(),
}, (table) => ({
  emailIdx: uniqueIndex("users_email_idx").on(table.email),
}));
"#;
    let nodes = extract_file("db/indexes.ts", src);
    let cols = column_names(&nodes);
    assert!(cols.contains(&"users.id"), "cols: {cols:?}");
    assert!(cols.contains(&"users.email"), "cols: {cols:?}");
    assert!(
        !cols.iter().any(|c| c.contains("emailidx")),
        "index callback must not become a column: {cols:?}"
    );
}

#[test]
fn drizzle_type_annotation_and_schema_qualified_builders() {
    let src = r#"
import * as d from "drizzle-orm/pg-core";

export const accounts = d.pgTable("accounts", {
  id: d.uuid("id").primaryKey(),
  settings: d.jsonb("settings").$type<AccountSettings>().notNull(),
  nickname: d.text("nickname").$type<string>(),
});
"#;
    let nodes = extract_file("db/accounts.ts", src);
    assert_eq!(column_node(&nodes, "accounts.id").detail, "string");
    assert_eq!(column_node(&nodes, "accounts.settings").detail, "object");
    assert_eq!(
        column_node(&nodes, "accounts.nickname").detail,
        "string | null"
    );
}

#[test]
fn drizzle_numeric_precision_and_decimal_options() {
    let src = r#"
export const prices = pgTable("prices", {
  id: serial("id").primaryKey(),
  amount: decimal("amount", { precision: 12, scale: 2 }).notNull(),
  tax: numeric("tax", { precision: 5, scale: 4 }),
});
"#;
    let nodes = extract_file("db/prices.ts", src);
    assert_eq!(column_node(&nodes, "prices.amount").detail, "number");
    assert_eq!(column_node(&nodes, "prices.tax").detail, "number | null");
}

#[test]
fn drizzle_multiple_tables_in_one_file() {
    let src = r#"
export const users = pgTable("users", {
  id: serial("id").primaryKey(),
  email: text("email").notNull(),
});

export const orders = pgTable("orders", {
  id: serial("id").primaryKey(),
  user_id: integer("user_id").notNull(),
});
"#;
    let nodes = extract_file("db/multi.ts", src);
    let cols = column_names(&nodes);
    for expected in ["users.id", "users.email", "orders.id", "orders.user_id"] {
        assert!(cols.contains(&expected), "missing {expected}: {cols:?}");
    }
}

#[test]
fn drizzle_columns_match_sql_schema_end_to_end() {
    let sql = r#"
CREATE TABLE users (
  id SERIAL PRIMARY KEY,
  email VARCHAR(255) NOT NULL,
  created_at TIMESTAMP NOT NULL
);
"#;
    let drizzle = r#"
export const users = pgTable("users", {
  id: serial("id").primaryKey(),
  email: varchar("email", { length: 255 }).notNull(),
  created_at: timestamp("created_at").notNull(),
});
"#;
    let mut nodes = extract_file("db/migrations/001_users.sql", sql);
    nodes.extend(extract_file("db/schema.ts", drizzle));
    let sql_cols: Vec<&str> = column_names(&nodes)
        .into_iter()
        .filter(|n| n.starts_with("users."))
        .collect();
    // Each column appears twice: once from SQL, once from Drizzle.
    for col in ["users.id", "users.email", "users.created_at"] {
        assert_eq!(
            sql_cols.iter().filter(|c| **c == col).count(),
            2,
            "expected SQL and Drizzle to agree on {col}: {sql_cols:?}"
        );
    }
    let ts_email = nodes
        .iter()
        .find(|n| n.kind == NodeKind::Column && n.name == "users.email" && n.lang == "ts")
        .expect("drizzle users.email");
    assert_eq!(ts_email.detail, "string");
}

#[test]
fn kysely_database_inline_table_mapping() {
    let src = r#"
import { Generated } from "kysely";

export interface Database {
  users: {
    id: Generated<number>;
    email: string;
  };
}
"#;
    let nodes = extract_file("src/db.ts", src);
    assert_eq!(column_node(&nodes, "users.id").detail, "number");
    assert_eq!(column_node(&nodes, "users.email").detail, "string");
}

#[test]
fn kysely_database_referenced_row_interface() {
    let src = r#"
import { Generated, ColumnType } from "kysely";

interface UsersTable {
  id: Generated<number>;
  email: string;
  display_name: string | null;
}

interface OrdersTable {
  id: Generated<number>;
  user_id: number;
  total_cents: number;
}

export interface Database {
  users: UsersTable;
  orders: OrdersTable;
}
"#;
    let nodes = extract_file("src/db.ts", src);
    assert_eq!(column_node(&nodes, "users.id").detail, "number");
    assert_eq!(column_node(&nodes, "users.email").detail, "string");
    assert_eq!(
        column_node(&nodes, "users.display_name").detail,
        "string | null"
    );
    assert_eq!(column_node(&nodes, "orders.user_id").detail, "number");
    assert_eq!(column_node(&nodes, "orders.total_cents").detail, "number");
}

#[test]
fn kysely_generated_and_column_type_wrappers() {
    let src = r#"
interface AccountsTable {
  id: ColumnType<number, never, never>;
  created_at: ColumnType<Date, string | undefined, never>;
  updated_at: ColumnType<Date, Date, Date>;
  note: ColumnType<string | null, string | null, string | null>;
  token: Generated<string>;
}

export interface Database {
  accounts: AccountsTable;
}
"#;
    let nodes = extract_file("src/db.ts", src);
    assert_eq!(column_node(&nodes, "accounts.id").detail, "number");
    assert_eq!(column_node(&nodes, "accounts.created_at").detail, "string");
    assert_eq!(column_node(&nodes, "accounts.updated_at").detail, "string");
    assert_eq!(column_node(&nodes, "accounts.note").detail, "string | null");
    assert_eq!(column_node(&nodes, "accounts.token").detail, "string");
}

#[test]
fn kysely_nullable_unions_and_arrays() {
    let src = r#"
interface PostsTable {
  id: Generated<number>;
  title: string;
  subtitle: string | null | undefined;
  tags: string[];
  scores: Array<number>;
  metadata: Record<string, unknown>;
  published: boolean | null;
}

interface Database {
  posts: PostsTable;
}
"#;
    let nodes = extract_file("src/db.ts", src);
    assert_eq!(column_node(&nodes, "posts.title").detail, "string");
    assert_eq!(
        column_node(&nodes, "posts.subtitle").detail,
        "string | null"
    );
    assert_eq!(column_node(&nodes, "posts.tags").detail, "string[]");
    assert_eq!(column_node(&nodes, "posts.scores").detail, "number[]");
    assert_eq!(column_node(&nodes, "posts.metadata").detail, "object");
    assert_eq!(
        column_node(&nodes, "posts.published").detail,
        "boolean | null"
    );
}

#[test]
fn kysely_type_alias_database_mapping() {
    let src = r#"
type Database = {
  sessions: {
    id: Generated<string>;
    expires_at: Date;
  };
};
"#;
    let nodes = extract_file("src/db.ts", src);
    assert_eq!(column_node(&nodes, "sessions.id").detail, "string");
    assert_eq!(column_node(&nodes, "sessions.expires_at").detail, "string");
}

#[test]
fn kysely_seam_ignore_suppresses_table_and_column() {
    let src = r#"
interface Database {
  // seam-ignore
  internal_audit: {
    id: Generated<number>;
  };
  users: {
    id: Generated<number>;
    password_hash: string; // seam-ignore
    // seam-ignore
    reset_token: string;
    email: string;
  };
}
"#;
    let nodes = extract_file("src/db.ts", src);
    assert_absent(&nodes, "internal_audit.id");
    assert_eq!(column_node(&nodes, "users.id").detail, "number");
    assert_eq!(column_node(&nodes, "users.email").detail, "string");
    assert_absent(&nodes, "users.password_hash");
    assert_absent(&nodes, "users.reset_token");
}

#[test]
fn kysely_multiple_tables_and_line_numbers() {
    let src = r#"
interface Database {
  users: {
    id: Generated<number>;
    email: string;
  };
}
"#;
    let nodes = extract_file("src/db.ts", src);
    assert_eq!(column_node(&nodes, "users.id").line, 4);
    assert_eq!(column_node(&nodes, "users.email").line, 5);
}

#[test]
fn drizzle_and_kysely_pair_cleanly_with_sql_schema() {
    let sql = r#"
CREATE TABLE orders (
  id SERIAL PRIMARY KEY,
  user_id INTEGER NOT NULL,
  total_cents BIGINT NOT NULL
);
"#;
    let drizzle = r#"
export const orders = pgTable("orders", {
  id: serial("id").primaryKey(),
  user_id: integer("user_id").notNull(),
  total_cents: bigint("total_cents", { mode: "number" }).notNull(),
});
"#;
    let kysely = r#"
interface OrdersTable {
  id: Generated<number>;
  user_id: number;
  total_cents: number;
}
export interface Database {
  orders: OrdersTable;
}
"#;
    let mut nodes = extract_file("migrations/001.sql", sql);
    nodes.extend(extract_file("drizzle/schema.ts", drizzle));
    nodes.extend(extract_file("kysely/db.ts", kysely));
    let cols = column_names(&nodes);
    for expected in ["orders.id", "orders.user_id", "orders.total_cents"] {
        assert_eq!(
            cols.iter().filter(|c| **c == expected).count(),
            3,
            "SQL + Drizzle + Kysely should all define {expected}: {cols:?}"
        );
    }
    for node in nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.lang == "ts")
    {
        let canonical = seam_core::ir::CanonicalType::from_lang("ts", &node.detail);
        assert_ne!(
            canonical,
            seam_core::ir::CanonicalType::Unknown,
            "ts column {} has canonical detail `{}`",
            node.name,
            node.detail
        );
    }
}

// ---------------------------------------------------------------------------
// SQLAlchemy 2.0 & Django ORM models
// ---------------------------------------------------------------------------

#[test]
fn sqlalchemy_2_declarative_mapped_columns() {
    let src = r##"
from datetime import datetime
from typing import Optional
from sqlalchemy import String, Integer, DateTime, Boolean
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column

class Base(DeclarativeBase):
    pass

class User(Base):
    __tablename__ = "users"
    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    email: Mapped[str] = mapped_column(String(255), unique=True)
    active: Mapped[bool] = mapped_column(Boolean, default=True)
    created_at: Mapped[datetime] = mapped_column(DateTime)
    nickname: Mapped[Optional[str]] = mapped_column(String(80))
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "users.id").detail, "int");
    assert_eq!(column_node(&nodes, "users.email").detail, "str");
    assert_eq!(column_node(&nodes, "users.active").detail, "bool");
    assert_eq!(column_node(&nodes, "users.created_at").detail, "datetime");
    assert_eq!(column_node(&nodes, "users.nickname").detail, "str | null");
    assert!(column_names(&nodes).contains(&"users.id"));
}

#[test]
fn sqlalchemy_legacy_declarative_base_columns() {
    let src = r##"
from sqlalchemy import Column, Integer, String, Boolean
from sqlalchemy.ext.declarative import declarative_base

Base = declarative_base()

class Order(Base):
    __tablename__ = "orders"
    id = Column(Integer, primary_key=True)
    status = Column(String(32), nullable=False)
    note = Column(String(200))
    paid = Column(Boolean, nullable=False, default=False)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "orders.id").detail, "int");
    assert_eq!(column_node(&nodes, "orders.status").detail, "str");
    assert_eq!(column_node(&nodes, "orders.note").detail, "str | null");
    assert_eq!(column_node(&nodes, "orders.paid").detail, "bool");
}

#[test]
fn sqlalchemy_mapped_column_nullability_overrides() {
    let src = r##"
from typing import Optional
from sqlalchemy.orm import Mapped, mapped_column

class Account(Base):
    __tablename__ = "accounts"
    id: Mapped[int] = mapped_column(primary_key=True)
    required_note: Mapped[Optional[str]] = mapped_column(nullable=False)
    optional_name: Mapped[str] = mapped_column(nullable=True)
    inferred_required: Mapped[str] = mapped_column()
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "accounts.id").detail, "int");
    assert_eq!(column_node(&nodes, "accounts.required_note").detail, "str");
    assert_eq!(
        column_node(&nodes, "accounts.optional_name").detail,
        "str | null"
    );
    assert_eq!(
        column_node(&nodes, "accounts.inferred_required").detail,
        "str"
    );
}

#[test]
fn sqlalchemy_optional_union_spellings() {
    let src = r##"
from typing import Optional, Union
from sqlalchemy.orm import Mapped, mapped_column

class Booking(Base):
    __tablename__ = "bookings"
    id: Mapped[int] = mapped_column(primary_key=True)
    a: Mapped[Optional[str]] = mapped_column()
    b: Mapped[str | None] = mapped_column()
    c: Mapped[Union[int, None]] = mapped_column()
    d: Mapped[str] = mapped_column()
    e: Mapped[Optional[bool]] = mapped_column()
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "bookings.a").detail, "str | null");
    assert_eq!(column_node(&nodes, "bookings.b").detail, "str | null");
    assert_eq!(column_node(&nodes, "bookings.c").detail, "int | null");
    assert_eq!(column_node(&nodes, "bookings.d").detail, "str");
    assert_eq!(column_node(&nodes, "bookings.e").detail, "bool | null");
}

#[test]
fn sqlalchemy_foreign_key_mapped_column() {
    let src = r##"
from datetime import datetime
from sqlalchemy import DateTime, ForeignKey, Integer, String
from sqlalchemy.orm import Mapped, mapped_column

class Order(Base):
    __tablename__ = "orders"
    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    user_id: Mapped[int] = mapped_column(ForeignKey("users.id", ondelete="CASCADE"), nullable=False)
    placed_at: Mapped[datetime] = mapped_column(DateTime(timezone=True))
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "orders.id").detail, "int");
    assert_eq!(column_node(&nodes, "orders.user_id").detail, "int");
    assert_eq!(column_node(&nodes, "orders.placed_at").detail, "datetime");
}

#[test]
fn sqlalchemy_foreign_key_legacy_column() {
    let src = r##"
from sqlalchemy import Column, ForeignKey, Integer, Numeric, String

class OrderLine(Base):
    __tablename__ = "order_lines"
    id = Column(Integer, primary_key=True)
    order_id = Column("order_id_fk", Integer, ForeignKey("orders.id"), nullable=False)
    sku = Column(String(64), nullable=False)
    price = Column(Numeric(10, 2), nullable=False)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "order_lines.id").detail, "int");
    assert_eq!(column_node(&nodes, "order_lines.order_id_fk").detail, "int");
    assert_absent(&nodes, "order_lines.order_id");
    assert_eq!(column_node(&nodes, "order_lines.sku").detail, "str");
    assert_eq!(column_node(&nodes, "order_lines.price").detail, "float");
}

#[test]
fn sqlalchemy_explicit_column_name_overrides_attribute() {
    let src = r##"
from sqlalchemy import Column, Integer, String
from sqlalchemy.orm import Mapped, mapped_column

class Person(Base):
    __tablename__ = "people"
    user_id: Mapped[int] = mapped_column("account_id", Integer, primary_key=True)
    full_name: Mapped[str] = mapped_column("display_name", String(120), nullable=False)
    from_legacy = Column("legacy_col", String(10), nullable=True)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "people.account_id").detail, "int");
    assert_eq!(column_node(&nodes, "people.display_name").detail, "str");
    assert_eq!(
        column_node(&nodes, "people.legacy_col").detail,
        "str | null"
    );
    assert_absent(&nodes, "people.user_id");
    assert_absent(&nodes, "people.full_name");
}

#[test]
fn sqlalchemy_special_column_types() {
    let src = r##"
from datetime import date, time
from uuid import UUID
from sqlalchemy import JSON, ARRAY, LargeBinary, Date, Time, Uuid
from sqlalchemy.orm import Mapped, mapped_column

class Event(Base):
    __tablename__ = "events"
    id: Mapped[UUID] = mapped_column(Uuid, primary_key=True)
    payload: Mapped[dict] = mapped_column(JSON)
    labels: Mapped[list] = mapped_column(ARRAY)
    raw: Mapped[str] = mapped_column(LargeBinary, nullable=False)
    day: Mapped[date] = mapped_column(Date)
    at: Mapped[time] = mapped_column(Time)
    unknown_field: Mapped[str] = mapped_column(CustomType())
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "events.id").detail, "UUID");
    assert_eq!(column_node(&nodes, "events.payload").detail, "dict");
    assert_eq!(column_node(&nodes, "events.labels").detail, "list");
    assert_eq!(column_node(&nodes, "events.raw").detail, "str");
    assert_eq!(column_node(&nodes, "events.day").detail, "date");
    assert_eq!(column_node(&nodes, "events.at").detail, "time");
    // Unknown explicit type falls back to the mapped annotation.
    assert_eq!(column_node(&nodes, "events.unknown_field").detail, "str");
}

#[test]
fn sqlalchemy_multiline_mapped_column_definitions() {
    let src = r##"
from datetime import datetime
from sqlalchemy import DateTime, String, Text, func
from sqlalchemy.orm import Mapped, mapped_column

class Article(Base):
    __tablename__ = "articles"
    id: Mapped[int] = mapped_column(
        primary_key=True,
    )
    title: Mapped[str] = mapped_column(
        String(200),
        nullable=False,
        index=True,
    )
    body: Mapped[str | None] = mapped_column(
        Text,
        default=None,
    )
    published_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True),
        server_default=func.now(),
        nullable=False,
    )
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "articles.id").detail, "int");
    assert_eq!(column_node(&nodes, "articles.title").detail, "str");
    assert_eq!(column_node(&nodes, "articles.body").detail, "str | null");
    assert_eq!(
        column_node(&nodes, "articles.published_at").detail,
        "datetime"
    );
}

#[test]
fn sqlalchemy_relationships_are_not_columns() {
    let src = r##"
from sqlalchemy import ForeignKey, Integer, String
from sqlalchemy.orm import Mapped, mapped_column, relationship

class User(Base):
    __tablename__ = "users"
    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    email: Mapped[str] = mapped_column(String(255))
    orders: Mapped[list["Order"]] = relationship(back_populates="user")

class Order(Base):
    __tablename__ = "orders"
    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    user_id: Mapped[int] = mapped_column(Integer, ForeignKey("users.id"))
"##;
    let nodes = extract_file("app/models.py", src);
    let names = column_names(&nodes);
    assert!(names.contains(&"users.id"), "cols: {names:?}");
    assert!(names.contains(&"users.email"), "cols: {names:?}");
    assert!(names.contains(&"orders.user_id"), "cols: {names:?}");
    assert!(
        !names
            .iter()
            .any(|n| n.contains("orders") && n.starts_with("users.")),
        "relationship must not emit a column: {names:?}"
    );
    assert_eq!(
        nodes.iter().filter(|n| n.kind == NodeKind::Column).count(),
        4
    );
}

#[test]
fn sqlalchemy_default_table_name_lowercased_class() {
    let src = r##"
from sqlalchemy import Column, Integer, String

class Invoice(Base):
    id = Column(Integer, primary_key=True)
    number = Column(String(40), nullable=False)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "invoice.id").detail, "int");
    assert_eq!(column_node(&nodes, "invoice.number").detail, "str");
}

#[test]
fn sqlalchemy_tablename_aliases_and_seam_ignore() {
    let src = r##"
from sqlalchemy import Column, Integer, String
from sqlalchemy.orm import Mapped, mapped_column

class Secret(Base):
    __tablename__ = "secrets"
    id: Mapped[int] = mapped_column(primary_key=True)
    password_hash: Mapped[str] = mapped_column(String(255))  # seam-ignore
    # seam-ignore
    reset_token: Mapped[str] = mapped_column(String(255))
    encrypted: Mapped[str] = mapped_column(String(255), nullable=False)
"##;
    let nodes = extract_file("app/models.py", src);
    assert!(column_names(&nodes).contains(&"secrets.id"));
    assert!(column_names(&nodes).contains(&"secrets.encrypted"));
    assert_absent(&nodes, "secrets.password_hash");
    assert_absent(&nodes, "secrets.reset_token");
}

#[test]
fn sqlalchemy_multi_line_seam_ignore_suppresses_field() {
    let src = r##"
from sqlalchemy.orm import Mapped, mapped_column

class User(Base):
    __tablename__ = "users"
    id: Mapped[int] = mapped_column(primary_key=True)
    # seam-ignore
    legacy: Mapped[str] = mapped_column(
        nullable=False,
        index=True,
    )
    email: Mapped[str] = mapped_column(nullable=False)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "users.email").detail, "str");
    assert_absent(&nodes, "users.legacy");
}

#[test]
fn sqlalchemy_column_indented_comments_and_annotations_ignored_safely() {
    let src = r##"
from sqlalchemy import Column, Integer, String

class Widget(Base):
    __tablename__ = "widgets"
    # a comment = with equals
    id = Column(Integer, primary_key=True)
    label = Column(String(40), nullable=False)  # comment (with parens
    description = Column(String(200))
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "widgets.id").detail, "int");
    assert_eq!(column_node(&nodes, "widgets.label").detail, "str");
    assert_eq!(
        column_node(&nodes, "widgets.description").detail,
        "str | null"
    );
}

#[test]
fn sqlalchemy_undeclared_base_still_extracts_legacy_columns() {
    let src = r##"
from sqlalchemy import Column, DateTime, Integer, String
from sqlalchemy.orm import declarative_base

Base = declarative_base()

class Job(Base):
    __tablename__ = "jobs"
    id = Column(Integer, primary_key=True)
    queue = Column(String(50), nullable=False, index=True)
    finished_at = Column(DateTime, nullable=True)
    attempts = Column(Integer, nullable=False, default=0)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "jobs.queue").detail, "str");
    assert_eq!(
        column_node(&nodes, "jobs.finished_at").detail,
        "datetime | null"
    );
    assert_eq!(column_node(&nodes, "jobs.attempts").detail, "int");
}

#[test]
fn django_model_basic_field_types() {
    let src = r##"
from django.db import models

class User(models.Model):
    id = models.BigAutoField(primary_key=True)
    email = models.EmailField(max_length=255)
    bio = models.TextField(blank=True)
    age = models.IntegerField(null=True)
    score = models.FloatField(null=True)
    active = models.BooleanField(default=True)
    created_at = models.DateTimeField(auto_now_add=True)
    birthday = models.DateField(null=True)
    uid = models.UUIDField(null=True)
    settings = models.JSONField(null=True)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "user.id").detail, "int");
    assert_eq!(column_node(&nodes, "user.email").detail, "str");
    assert_eq!(column_node(&nodes, "user.bio").detail, "str");
    assert_eq!(column_node(&nodes, "user.age").detail, "int | null");
    assert_eq!(column_node(&nodes, "user.score").detail, "float | null");
    assert_eq!(column_node(&nodes, "user.active").detail, "bool");
    assert_eq!(column_node(&nodes, "user.created_at").detail, "datetime");
    assert_eq!(column_node(&nodes, "user.birthday").detail, "date | null");
    assert_eq!(column_node(&nodes, "user.uid").detail, "UUID | null");
    assert_eq!(column_node(&nodes, "user.settings").detail, "dict | null");
}

#[test]
fn django_null_vs_blank_semantics() {
    let src = r##"
from django.db import models

class Profile(models.Model):
    required = models.CharField(max_length=100)
    blank_only = models.CharField(max_length=100, blank=True)
    null_only = models.CharField(max_length=100, null=True)
    null_and_blank = models.CharField(max_length=100, null=True, blank=True)
    explicit_not_null = models.CharField(max_length=100, null=False)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "profile.required").detail, "str");
    assert_eq!(column_node(&nodes, "profile.blank_only").detail, "str");
    assert_eq!(
        column_node(&nodes, "profile.null_only").detail,
        "str | null"
    );
    assert_eq!(
        column_node(&nodes, "profile.null_and_blank").detail,
        "str | null"
    );
    assert_eq!(
        column_node(&nodes, "profile.explicit_not_null").detail,
        "str"
    );
}

#[test]
fn django_db_table_meta_and_db_column() {
    let src = r##"
from django.db import models

class Customer(models.Model):
    class Meta:
        db_table = "customers"
        ordering = ["id"]

    id = models.AutoField(primary_key=True)
    full_name = models.CharField("full name", max_length=120, db_column="full_name")
    legacy = models.IntegerField(db_column="legacy_id", null=True)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "customers.id").detail, "int");
    assert_eq!(column_node(&nodes, "customers.full_name").detail, "str");
    assert_eq!(
        column_node(&nodes, "customers.legacy_id").detail,
        "int | null"
    );
    assert_absent(&nodes, "customers.legacy");
}

#[test]
fn django_foreign_key_and_one_to_one_columns() {
    let src = r##"
from django.db import models

class Order(models.Model):
    id = models.BigAutoField(primary_key=True)
    user = models.ForeignKey("User", on_delete=models.CASCADE)
    billing = models.ForeignKey("Billing", on_delete=models.SET_NULL, null=True, db_column="billing_id")
    profile = models.OneToOneField("Profile", on_delete=models.CASCADE)
    currency = models.CharField(max_length=3, default="USD")
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "order.id").detail, "int");
    assert_eq!(column_node(&nodes, "order.user_id").detail, "int");
    assert_eq!(column_node(&nodes, "order.billing_id").detail, "int | null");
    assert_eq!(column_node(&nodes, "order.profile_id").detail, "int");
    assert_eq!(column_node(&nodes, "order.currency").detail, "str");
}

#[test]
fn django_many_to_many_and_reverse_relations_ignored() {
    let src = r##"
from django.db import models

class Group(models.Model):
    id = models.AutoField(primary_key=True)
    name = models.CharField(max_length=80, unique=True)
    members = models.ManyToManyField("User", related_name="groups")
"##;
    let nodes = extract_file("app/models.py", src);
    let names = column_names(&nodes);
    assert!(names.contains(&"group.id"));
    assert!(names.contains(&"group.name"));
    assert!(
        !names.iter().any(|n| n.contains("members")),
        "ManyToManyField must not become a column: {names:?}"
    );
}

#[test]
fn django_seam_ignore_suppresses_fields() {
    let src = r##"
from django.db import models

class User(models.Model):
    id = models.AutoField(primary_key=True)
    password_hash = models.CharField(max_length=255)  # seam-ignore
    # seam-ignore
    api_secret = models.CharField(max_length=255)
    email = models.EmailField(max_length=255)
"##;
    let nodes = extract_file("app/models.py", src);
    assert!(column_names(&nodes).contains(&"user.email"));
    assert_absent(&nodes, "user.password_hash");
    assert_absent(&nodes, "user.api_secret");
}

#[test]
fn django_multiline_field_definition() {
    let src = r##"
from django.db import models
from django.db.models import Q

class Product(models.Model):
    id = models.BigAutoField(primary_key=True)
    name = models.CharField(
        max_length=200,
        db_index=True,
    )
    price = models.DecimalField(
        max_digits=10,
        decimal_places=2,
        null=True,
    )
    sku = models.CharField(
        max_length=64,
        db_column="sku_code",
        unique=True,
    )
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "product.name").detail, "str");
    assert_eq!(column_node(&nodes, "product.price").detail, "float | null");
    assert_eq!(column_node(&nodes, "product.sku_code").detail, "str");
}

#[test]
fn django_auto_field_primary_key_is_non_null() {
    let src = r##"
from django.db import models

class Log(models.Model):
    id = models.AutoField(primary_key=True, null=True)
    message = models.TextField()
    level = models.CharField(max_length=10, null=True)
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "log.id").detail, "int");
    assert_eq!(column_node(&nodes, "log.message").detail, "str");
    assert_eq!(column_node(&nodes, "log.level").detail, "str | null");
}

#[test]
fn sqlalchemy_and_django_match_sql_migration_columns() {
    let sql = r##"
CREATE TABLE customers (
  id BIGSERIAL PRIMARY KEY,
  email VARCHAR(255) NOT NULL,
  nickname VARCHAR(100)
);
"##;
    let sqlalchemy = r##"
from sqlalchemy.orm import Mapped, mapped_column

class Customer(Base):
    __tablename__ = "customers"
    id: Mapped[int] = mapped_column(primary_key=True)
    email: Mapped[str] = mapped_column(nullable=False)
    nickname: Mapped[str | None] = mapped_column()
"##;
    let django = r##"
from django.db import models

class Customer(models.Model):
    class Meta:
        db_table = "customers"
    id = models.BigAutoField(primary_key=True)
    email = models.EmailField(max_length=255)
    nickname = models.CharField(max_length=100, null=True)
"##;
    let mut nodes = extract_file("db/migrations/001.sql", sql);
    nodes.extend(extract_file("app/sqlalchemy_models.py", sqlalchemy));
    nodes.extend(extract_file("app/django_models.py", django));
    let cols = column_names(&nodes);
    for expected in ["customers.id", "customers.email", "customers.nickname"] {
        assert_eq!(
            cols.iter().filter(|c| **c == expected).count(),
            3,
            "SQL + SQLAlchemy + Django should all define {expected}: {cols:?}"
        );
    }
}

#[test]
fn tortoise_orm_table_and_fields() {
    let src = r##"
from tortoise import fields
from tortoise.models import Model

class Event(Model):
    id = fields.IntField(pk=True)
    name = fields.CharField(max_length=100)
    note = fields.TextField(null=True)

    class Meta:
        table = "events"
"##;
    let nodes = extract_file("app/models.py", src);
    assert_eq!(column_node(&nodes, "events.id").detail, "int");
    assert_eq!(column_node(&nodes, "events.name").detail, "str");
    assert_eq!(column_node(&nodes, "events.note").detail, "str | null");
}

#[test]
fn orm_models_emit_present_column_shape_with_line_numbers() {
    let src = r##"
from sqlalchemy.orm import Mapped, mapped_column

class Item(Base):
    __tablename__ = "items"
    id: Mapped[int] = mapped_column(primary_key=True)
    name: Mapped[str] = mapped_column(nullable=False)
"##;
    let nodes = extract_file("app/models.py", src);
    let id = column_node(&nodes, "items.id");
    assert_eq!(id.shape, "present");
    assert_eq!(id.line, 6);
    let name = column_node(&nodes, "items.name");
    assert_eq!(name.shape, "present");
    assert_eq!(name.line, 7);
}

// ---------------------------------------------------------------------------
// Go structs: GORM / sqlc / Ent hardening
// ---------------------------------------------------------------------------

fn go_field<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing Go field `{name}`; got: {:?}",
                nodes
                    .iter()
                    .filter(|n| n.kind == NodeKind::JsonField)
                    .map(|n| &n.name)
                    .collect::<Vec<_>>()
            )
        })
}

fn go_field_names(nodes: &[seam_core::ir::ContractNode]) -> Vec<&str> {
    nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && n.name.contains('.'))
        .map(|n| n.name.as_str())
        .collect()
}

#[test]
fn go_pointer_fields_mark_nullability() {
    let src = r##"
package models

type Profile struct {
    Bio       *string   `json:"bio"`
    Age       *int64    `json:"age"`
    Verified  *bool     `json:"verified"`
    Scores    *[]float64 `json:"scores"`
}
"##;
    let nodes = extract_file("models/profile.go", src);
    assert_eq!(go_field(&nodes, "Profile.bio").detail, "*string");
    assert_eq!(go_field(&nodes, "Profile.age").detail, "*int64");
    assert_eq!(go_field(&nodes, "Profile.verified").detail, "*bool");
    assert_eq!(go_field(&nodes, "Profile.scores").detail, "*[]float64");
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Profile.bio").detail),
        seam_core::ir::CanonicalType::String
    );
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Profile.age").detail),
        seam_core::ir::CanonicalType::Number
    );
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Profile.verified").detail),
        seam_core::ir::CanonicalType::Boolean
    );
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Profile.scores").detail),
        seam_core::ir::CanonicalType::Array
    );
}

#[test]
fn go_sql_null_wrappers_map_to_nullable_primitives() {
    let src = r##"
package models

import "database/sql"

type Invoice struct {
    Note       sql.NullString  `json:"note"`
    Total      sql.NullInt64   `json:"total"`
    Count      sql.NullInt32   `json:"count"`
    Code       sql.NullInt16   `json:"code"`
    Flag       sql.NullByte    `json:"flag"`
    Rate       sql.NullFloat64 `json:"rate"`
    Paid       sql.NullBool    `json:"paid"`
    SettledAt  sql.NullTime    `json:"settled_at"`
}
"##;
    let nodes = extract_file("models/invoice.go", src);
    assert_eq!(go_field(&nodes, "Invoice.note").detail, "*string");
    assert_eq!(go_field(&nodes, "Invoice.total").detail, "*int64");
    assert_eq!(go_field(&nodes, "Invoice.count").detail, "*int32");
    assert_eq!(go_field(&nodes, "Invoice.code").detail, "*int16");
    assert_eq!(go_field(&nodes, "Invoice.flag").detail, "*byte");
    assert_eq!(go_field(&nodes, "Invoice.rate").detail, "*float64");
    assert_eq!(go_field(&nodes, "Invoice.paid").detail, "*bool");
    assert_eq!(go_field(&nodes, "Invoice.settled_at").detail, "*string");
    for (name, expected) in [
        ("Invoice.note", seam_core::ir::CanonicalType::String),
        ("Invoice.total", seam_core::ir::CanonicalType::Number),
        ("Invoice.paid", seam_core::ir::CanonicalType::Boolean),
    ] {
        assert_eq!(
            seam_core::ir::CanonicalType::from_go(&go_field(&nodes, name).detail),
            expected,
            "{name}"
        );
    }
}

#[test]
fn go_sql_null_generic_wrappers() {
    let src = r##"
package models

import "database/sql"

type Event struct {
    Name string          `json:"name"`
    Note sql.Null[string] `json:"note"`
    Age  sql.Null[int64]  `json:"age"`
    At   sql.Null[time.Time] `json:"at"`
}
"##;
    let nodes = extract_file("models/event.go", src);
    assert_eq!(go_field(&nodes, "Event.note").detail, "*string");
    assert_eq!(go_field(&nodes, "Event.age").detail, "*int64");
    assert_eq!(go_field(&nodes, "Event.at").detail, "*string");
}

#[test]
fn go_pgtype_wrappers_map_to_nullable_types() {
    let src = r##"
package models

import "github.com/jackc/pgx/v5/pgtype"

type Product struct {
    ID         pgtype.UUID        `json:"id"`
    Name       pgtype.Text        `json:"name"`
    Sku        pgtype.Varchar     `json:"sku"`
    Stock      pgtype.Int4        `json:"stock"`
    Views      pgtype.Int8        `json:"views"`
    Weight     pgtype.Float8      `json:"weight"`
    Price      pgtype.Numeric     `json:"price"`
    Active     pgtype.Bool        `json:"active"`
    CreatedAt  pgtype.Timestamptz `json:"created_at"`
    Published  pgtype.Date        `json:"published"`
    Metadata   pgtype.JSONB       `json:"metadata"`
    Raw        pgtype.Bytea       `json:"raw"`
}
"##;
    let nodes = extract_file("models/product.go", src);
    assert_eq!(go_field(&nodes, "Product.id").detail, "*string");
    assert_eq!(go_field(&nodes, "Product.name").detail, "*string");
    assert_eq!(go_field(&nodes, "Product.sku").detail, "*string");
    assert_eq!(go_field(&nodes, "Product.stock").detail, "*int32");
    assert_eq!(go_field(&nodes, "Product.views").detail, "*int64");
    assert_eq!(go_field(&nodes, "Product.weight").detail, "*float64");
    assert_eq!(go_field(&nodes, "Product.price").detail, "*float64");
    assert_eq!(go_field(&nodes, "Product.active").detail, "*bool");
    assert_eq!(go_field(&nodes, "Product.created_at").detail, "*string");
    assert_eq!(go_field(&nodes, "Product.published").detail, "*string");
    assert_eq!(go_field(&nodes, "Product.metadata").detail, "*object");
    assert_eq!(go_field(&nodes, "Product.raw").detail, "*[]byte");
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Product.metadata").detail),
        seam_core::ir::CanonicalType::Object
    );
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Product.stock").detail),
        seam_core::ir::CanonicalType::Number
    );
}

#[test]
fn go_uuid_fields_normalize_to_strings() {
    let src = r##"
package models

import "github.com/google/uuid"

type Session struct {
    ID         uuid.UUID      `json:"id"`
    UserID     *uuid.UUID     `json:"user_id"`
    ParentID   uuid.NullUUID  `json:"parent_id"`
    ExternalID string         `json:"external_id"`
}
"##;
    let nodes = extract_file("models/session.go", src);
    assert_eq!(go_field(&nodes, "Session.id").detail, "string");
    assert_eq!(go_field(&nodes, "Session.user_id").detail, "*string");
    assert_eq!(go_field(&nodes, "Session.parent_id").detail, "*string");
    assert_eq!(go_field(&nodes, "Session.external_id").detail, "string");
}

#[test]
fn go_json_raw_message_and_bytes_fields() {
    let src = r##"
package models

import "encoding/json"

type Webhook struct {
    Payload     json.RawMessage   `json:"payload"`
    Optional    *json.RawMessage  `json:"optional"`
    RawBytes    []byte            `json:"raw_bytes"`
    Labels      []string          `json:"labels"`
    Meta        map[string]any    `json:"meta"`
}
"##;
    let nodes = extract_file("models/webhook.go", src);
    assert_eq!(
        go_field(&nodes, "Webhook.payload").detail,
        "json.RawMessage"
    );
    assert_eq!(
        go_field(&nodes, "Webhook.optional").detail,
        "*json.RawMessage"
    );
    assert_eq!(go_field(&nodes, "Webhook.raw_bytes").detail, "[]byte");
    assert_eq!(go_field(&nodes, "Webhook.labels").detail, "[]string");
    assert_eq!(go_field(&nodes, "Webhook.meta").detail, "object");
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Webhook.payload").detail),
        seam_core::ir::CanonicalType::String
    );
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Webhook.raw_bytes").detail),
        seam_core::ir::CanonicalType::String
    );
    assert_eq!(
        seam_core::ir::CanonicalType::from_go(&go_field(&nodes, "Webhook.meta").detail),
        seam_core::ir::CanonicalType::Object
    );
}

#[test]
fn go_slices_arrays_maps_and_any_normalize() {
    let src = r##"
package models

type Bag struct {
    IDs      []int64            `json:"ids"`
    Fixed    [4]byte            `json:"fixed"`
    Ptrs     []*string          `json:"ptrs"`
    Matrix   [][]int            `json:"matrix"`
    Data     map[string][]int   `json:"data"`
    Anything any                `json:"anything"`
    Legacy   interface{}        `json:"legacy"`
    Duration time.Duration      `json:"duration"`
    At       time.Time          `json:"at"`
}
"##;
    let nodes = extract_file("models/bag.go", src);
    assert_eq!(go_field(&nodes, "Bag.ids").detail, "[]int64");
    assert_eq!(go_field(&nodes, "Bag.fixed").detail, "[]byte");
    assert_eq!(go_field(&nodes, "Bag.ptrs").detail, "[]*string");
    assert_eq!(go_field(&nodes, "Bag.matrix").detail, "[][]int");
    assert_eq!(go_field(&nodes, "Bag.data").detail, "object");
    assert_eq!(go_field(&nodes, "Bag.anything").detail, "any");
    assert_eq!(go_field(&nodes, "Bag.legacy").detail, "any");
    assert_eq!(go_field(&nodes, "Bag.duration").detail, "int64");
    assert_eq!(go_field(&nodes, "Bag.at").detail, "string");
}

#[test]
fn go_tag_precedence_json_over_db_over_gorm_column() {
    let src = r##"
package models

type Order struct {
    TotalCents int64  `json:"total_cents" db:"total_cents_db" gorm:"column:total_cents_gorm"`
    CustomerID int64  `db:"customer_id_db" gorm:"column:customer_id_gorm"`
    Currency   string `gorm:"column:currency_code"`
    Plain      string
}
"##;
    let nodes = extract_file("models/order.go", src);
    assert_eq!(go_field(&nodes, "Order.total_cents").detail, "int64");
    assert!(go_field_names(&nodes).contains(&"Order.total_cents"));
    assert_absent(&nodes, "Order.total_cents_db");
    assert_absent(&nodes, "Order.total_cents_gorm");
    assert_eq!(go_field(&nodes, "Order.customer_id_db").detail, "int64");
    assert_absent(&nodes, "Order.customer_id_gorm");
    assert_eq!(go_field(&nodes, "Order.currency_code").detail, "string");
    assert_eq!(go_field(&nodes, "Order.Plain").detail, "string");
}

#[test]
fn go_gorm_tag_options_and_column_selection() {
    let src = r##"
package models

type Cart struct {
    ID          uint    `gorm:"primaryKey"`
    UserID      uint    `gorm:"primaryKey;not null"`
    TotalCents  int64   `gorm:"column:total_cents;type:bigint;not null"`
    CouponCode  string  `gorm:"type:varchar(32);column:coupon_code;index"`
    Ignored     bool    `gorm:"-"`
    CreatedAt   time.Time `gorm:"column:created_at;autoCreateTime"`
}
"##;
    let nodes = extract_file("models/cart.go", src);
    assert_eq!(go_field(&nodes, "Cart.ID").detail, "uint");
    assert_eq!(go_field(&nodes, "Cart.UserID").detail, "uint");
    assert_eq!(go_field(&nodes, "Cart.total_cents").detail, "int64");
    assert_eq!(go_field(&nodes, "Cart.coupon_code").detail, "string");
    assert_eq!(go_field(&nodes, "Cart.Ignored").detail, "bool");
    assert_eq!(go_field(&nodes, "Cart.created_at").detail, "string");
}

#[test]
fn go_json_empty_name_falls_back_to_db_gorm_or_field_name() {
    let src = r##"
package models

type Item struct {
    SKU        string `json:",omitempty" db:"sku_code"`
    Barcode    string `json:",omitempty" gorm:"column:barcode_code"`
    Notes      string `json:",omitempty"`
    Both       string `json:",string" db:"both_db" gorm:"column:both_gorm"`
}
"##;
    let nodes = extract_file("models/item.go", src);
    assert!(go_field_names(&nodes).contains(&"Item.sku_code"));
    assert_absent(&nodes, "Item.SKU");
    assert!(go_field_names(&nodes).contains(&"Item.barcode_code"));
    assert_absent(&nodes, "Item.Barcode");
    assert_eq!(go_field(&nodes, "Item.Notes").detail, "string");
    assert!(go_field_names(&nodes).contains(&"Item.both_db"));
    assert_absent(&nodes, "Item.both_gorm");
}

#[test]
fn go_json_dash_skips_even_with_db_and_gorm_tags() {
    let src = r##"
package models

type Secret struct {
    ID        int    `json:"id" db:"id"`
    Password  string `json:"-" db:"password_hash" gorm:"column:password_hash"`
    Token     string `json:"token" db:"-" gorm:"column:token_col"`
    Visible   string `db:"-" json:"visible"`
}
"##;
    let nodes = extract_file("models/secret.go", src);
    assert_eq!(go_field(&nodes, "Secret.id").detail, "int");
    assert_absent(&nodes, "Secret.Password");
    assert_absent(&nodes, "Secret.password_hash");
    assert_eq!(go_field(&nodes, "Secret.token").detail, "string");
    assert_eq!(go_field(&nodes, "Secret.visible").detail, "string");
}

#[test]
fn go_embedded_struct_fields_are_promoted() {
    let src = r##"
package models

type Timestamps struct {
    CreatedAt time.Time `json:"created_at"`
    UpdatedAt time.Time `json:"updated_at"`
}

type User struct {
    Timestamps
    ID    int    `json:"id"`
    Email string `json:"email"`
}
"##;
    let nodes = extract_file("models/user.go", src);
    assert_eq!(go_field(&nodes, "User.id").detail, "int");
    assert_eq!(go_field(&nodes, "User.email").detail, "string");
    assert_eq!(go_field(&nodes, "User.created_at").detail, "string");
    assert_eq!(go_field(&nodes, "User.updated_at").detail, "string");
    assert_eq!(go_field(&nodes, "Timestamps.created_at").detail, "string");
    assert_eq!(go_field(&nodes, "User").shape, "struct");
}

#[test]
fn go_embedded_pointer_and_nested_embedding() {
    let src = r##"
package models

type Identifiable struct {
    ID int64 `json:"id"`
}

type Audited struct {
    *Identifiable
    CreatedAt time.Time `json:"created_at"`
}

type Order struct {
    Audited
    TotalCents int64 `json:"total_cents"`
}
"##;
    let nodes = extract_file("models/order.go", src);
    for expected in ["Order.id", "Order.created_at", "Order.total_cents"] {
        assert!(
            go_field_names(&nodes).contains(&expected),
            "missing {expected}: {:?}",
            go_field_names(&nodes)
        );
    }
    assert_eq!(go_field(&nodes, "Order.id").detail, "int64");
    assert_eq!(go_field(&nodes, "Order.created_at").detail, "string");
}

#[test]
fn go_direct_field_shadows_embedded_field() {
    let src = r##"
package models

type Base struct {
    ID    string `json:"id"`
    Email string `json:"email"`
}

type Account struct {
    Base
    ID int `json:"id"`
}
"##;
    let nodes = extract_file("models/account.go", src);
    assert_eq!(go_field(&nodes, "Account.id").detail, "int");
    assert_eq!(go_field(&nodes, "Account.email").detail, "string");
    assert_eq!(go_field(&nodes, "Base.id").detail, "string");
    let account_ids: Vec<_> = nodes.iter().filter(|n| n.name == "Account.id").collect();
    assert_eq!(account_ids.len(), 1);
}

#[test]
fn go_embedded_struct_with_json_tag_is_nested_object() {
    let src = r##"
package models

type Address struct {
    City string `json:"city"`
}

type Customer struct {
    Address `json:"address"`
    ID      int    `json:"id"`
}
"##;
    let nodes = extract_file("models/customer.go", src);
    assert_eq!(go_field(&nodes, "Customer.address").detail, "object");
    assert_absent(&nodes, "Customer.city");
    assert_eq!(go_field(&nodes, "Address.city").detail, "string");
}

#[test]
fn go_embedded_cycle_terminates() {
    let src = r##"
package models

type A struct {
    *B
    AName string `json:"a_name"`
}

type B struct {
    *A
    BName string `json:"b_name"`
}
"##;
    let nodes = extract_file("models/cycle.go", src);
    assert!(go_field_names(&nodes).contains(&"A.a_name"));
    assert!(go_field_names(&nodes).contains(&"A.b_name"));
    assert!(go_field_names(&nodes).contains(&"B.b_name"));
    assert!(go_field_names(&nodes).contains(&"B.a_name"));
}

#[test]
fn go_unresolved_external_embedded_struct_is_skipped() {
    let src = r##"
package models

import "gorm.io/gorm"

type Order struct {
    gorm.Model
    TotalCents int64 `json:"total_cents"`
}
"##;
    let nodes = extract_file("models/order.go", src);
    assert_eq!(go_field(&nodes, "Order.total_cents").detail, "int64");
    assert!(
        !go_field_names(&nodes).contains(&"Order.Model"),
        "external embed must not become a pseudo-column: {:?}",
        go_field_names(&nodes)
    );
}

#[test]
fn go_untagged_struct_fields_use_field_names() {
    let src = r##"
package config

type Config struct {
    Host  string
    Port  int
    Debug bool
}
"##;
    let nodes = extract_file("config/config.go", src);
    assert_eq!(go_field(&nodes, "Config.Host").detail, "string");
    assert_eq!(go_field(&nodes, "Config.Port").detail, "int");
    assert_eq!(go_field(&nodes, "Config.Debug").detail, "bool");
    assert_eq!(go_field(&nodes, "Config").shape, "struct");
}

#[test]
fn go_sqlc_db_tags_win_when_json_absent() {
    let src = r##"
package db

import "database/sql"

type Author struct {
    ID       int64          `db:"author_id"`
    FullName string         `db:"full_name" json:"full_name"`
    Bio      sql.NullString `db:"bio" json:"bio"`
}
"##;
    let nodes = extract_file("db/models.go", src);
    assert_eq!(go_field(&nodes, "Author.author_id").detail, "int64");
    assert_eq!(go_field(&nodes, "Author.full_name").detail, "string");
    assert_eq!(go_field(&nodes, "Author.bio").detail, "*string");
    assert_absent(&nodes, "Author.ID");
}

#[test]
fn go_seam_ignore_suppresses_structs_fields_and_embeds() {
    let src = r##"
package models

// seam-ignore
type Internal struct {
    ID int `json:"id"`
}

type Sensitive struct {
    SSN string `json:"ssn"`
}

type User struct {
    ID       int    `json:"id"`
    Password string `json:"password"` // seam-ignore
    // seam-ignore
    Token    string `json:"token"`
    // seam-ignore
    Sensitive
    Email    string `json:"email"`
}
"##;
    let nodes = extract_file("models/user.go", src);
    assert_eq!(go_field(&nodes, "User.id").detail, "int");
    assert_eq!(go_field(&nodes, "User.email").detail, "string");
    assert_absent(&nodes, "Internal.id");
    assert_absent(&nodes, "User.password");
    assert_absent(&nodes, "User.token");
    assert_absent(&nodes, "User.ssn");
    assert_eq!(go_field(&nodes, "Sensitive.ssn").detail, "string");
}

#[test]
fn go_struct_line_numbers_are_reported() {
    let src = r##"
package models

type User struct {
    ID    int    `json:"id"`
    Email string `json:"email"`
}
"##;
    let nodes = extract_file("models/user.go", src);
    assert_eq!(go_field(&nodes, "User.id").line, 5);
    assert_eq!(go_field(&nodes, "User.email").line, 6);
    assert_eq!(go_field(&nodes, "User").line, 4);
}

#[test]
fn go_comments_and_malformed_tags_do_not_break_parsing() {
    let src = r##"
package models

type Weird struct {
    // a comment with } and `json:"fake"`
    ID   int    `json:"id"` // trailing } comment
    Name string `json:"name" malformed`
    /* block comment */
    Age  int    `json:"age,omitempty" db:"age_col"`
}
"##;
    let nodes = extract_file("models/weird.go", src);
    assert_eq!(go_field(&nodes, "Weird.id").detail, "int");
    assert_eq!(go_field(&nodes, "Weird.name").detail, "string");
    assert_eq!(go_field(&nodes, "Weird.age").detail, "int");
    assert_absent(&nodes, "Weird.fake");
}

#[test]
fn go_multiple_names_generics_and_aliases() {
    let src = r##"
package models

type Pair struct {
    A, B string `db:"ab"`
}

type Page[T any] struct {
    Items []T   `json:"items"`
    Total int64 `json:"total"`
}

type Alias = Pair
"##;
    let nodes = extract_file("models/generics.go", src);
    assert_eq!(go_field(&nodes, "Pair.ab").detail, "string");
    assert_eq!(go_field(&nodes, "Page.items").detail, "[]T");
    assert_eq!(go_field(&nodes, "Page.total").detail, "int64");
    assert_absent(&nodes, "Alias.ab");
}

#[test]
fn go_field_without_tag_precedence_keeps_tagless_exported_field() {
    let src = r##"
package models

type Ping struct {
    LatencyMS float64 `json:"latency_ms"`
    Region    string  `json:"region,omitempty"`
    Internal  int     `json:"-" yaml:"internal"`
}
"##;
    let nodes = extract_file("models/ping.go", src);
    assert_eq!(go_field(&nodes, "Ping.latency_ms").detail, "float64");
    assert_eq!(go_field(&nodes, "Ping.region").detail, "string");
    assert_absent(&nodes, "Ping.Internal");
    assert_absent(&nodes, "Ping.internal");
}

#[test]
fn go_struct_with_only_ignored_fields_emits_nothing() {
    let src = r##"
package models

type Hidden struct {
    Secret string `json:"-"` // seam-ignore
}
"##;
    let nodes = extract_file("models/hidden.go", src);
    assert!(nodes.iter().all(|n| n.kind != NodeKind::JsonField));
}

// ---------------------------------------------------------------------------
// Rust: Diesel table!, SeaORM entities, Serde/Validator edge cases
// ---------------------------------------------------------------------------

fn rust_field<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing Rust JSON field `{name}`; got: {:?}",
                nodes
                    .iter()
                    .filter(|n| n.kind == NodeKind::JsonField)
                    .map(|n| &n.name)
                    .collect::<Vec<_>>()
            )
        })
}

fn rust_json_names(nodes: &[seam_core::ir::ContractNode]) -> Vec<&str> {
    nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect()
}

#[test]
fn diesel_table_macro_extracts_canonical_column_types() {
    let src = r#"
diesel::table! {
    users (id) {
        id -> Int4,
        email -> Varchar,
        display_name -> Text,
        age -> Int8,
        score -> Float8,
        active -> Bool,
        external_id -> Uuid,
        created_at -> Timestamp,
        metadata -> Jsonb,
        note -> Nullable<Text>,
        balance -> Nullable<Numeric>,
        small -> Int2,
        ratio -> Float4,
        born_on -> Date,
        avatar -> Bytea,
    }
}
"#;
    let nodes = extract_file("backend/src/schema.rs", src);
    assert_eq!(column_node(&nodes, "users.id").detail, "number");
    assert_eq!(column_node(&nodes, "users.email").detail, "string");
    assert_eq!(column_node(&nodes, "users.display_name").detail, "string");
    assert_eq!(column_node(&nodes, "users.age").detail, "number");
    assert_eq!(column_node(&nodes, "users.score").detail, "number");
    assert_eq!(column_node(&nodes, "users.active").detail, "boolean");
    assert_eq!(column_node(&nodes, "users.external_id").detail, "string");
    assert_eq!(column_node(&nodes, "users.created_at").detail, "string");
    assert_eq!(column_node(&nodes, "users.metadata").detail, "object");
    assert_eq!(column_node(&nodes, "users.note").detail, "string | null");
    assert_eq!(column_node(&nodes, "users.balance").detail, "number | null");
    assert_eq!(column_node(&nodes, "users.small").detail, "number");
    assert_eq!(column_node(&nodes, "users.ratio").detail, "number");
    assert_eq!(column_node(&nodes, "users.born_on").detail, "string");
    assert_eq!(column_node(&nodes, "users.avatar").detail, "string");
    assert!(nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .all(|n| n.lang == "rust" && n.shape == "present"));
}

#[test]
fn diesel_table_macro_handles_schema_prefix_and_missing_pk_list() {
    let src = r#"
table! {
    public.orders (id) {
        id -> Int4,
    }
}

table! {
    audit_log {
        entry -> Text,
        at -> Timestamptz,
    }
}
"#;
    let nodes = extract_file("src/schema.rs", src);
    assert_eq!(column_node(&nodes, "orders.id").detail, "number");
    assert_eq!(column_node(&nodes, "audit_log.entry").detail, "string");
    assert_eq!(column_node(&nodes, "audit_log.at").detail, "string");
    assert_absent(&nodes, "public.orders.id");
}

#[test]
fn diesel_table_macro_array_and_nested_nullable_types() {
    let src = r#"
table! {
    posts (id) {
        id -> Int4,
        tags -> Array<Text>,
        maybe_tags -> Nullable<Array<Text>>,
        scores -> Array<Int4>,
        nullable_elements -> Array<Nullable<Text>>,
        matrix -> Array<Array<Int4>>,
        unsigned_count -> Unsigned<BigInt>,
    }
}
"#;
    let nodes = extract_file("src/schema.rs", src);
    assert_eq!(column_node(&nodes, "posts.tags").detail, "unknown[]");
    assert_eq!(
        column_node(&nodes, "posts.maybe_tags").detail,
        "unknown[] | null"
    );
    assert_eq!(column_node(&nodes, "posts.scores").detail, "unknown[]");
    assert_eq!(
        column_node(&nodes, "posts.nullable_elements").detail,
        "unknown[]"
    );
    assert_eq!(column_node(&nodes, "posts.matrix").detail, "unknown[]");
    assert_eq!(column_node(&nodes, "posts.unsigned_count").detail, "number");
}

#[test]
fn diesel_sql_name_attributes_override_table_and_column_names() {
    let src = r#"
table! {
    #[sql_name = "accounts"]
    legacy_users (id) {
        #[sql_name = "user_id"]
        id -> Int4,
        #[max_length = 255]
        #[sql_name = "email_address"]
        email -> Varchar,
        plain -> Bool,
    }
}
"#;
    let nodes = extract_file("src/schema.rs", src);
    assert_eq!(column_node(&nodes, "accounts.user_id").detail, "number");
    assert_eq!(
        column_node(&nodes, "accounts.email_address").detail,
        "string"
    );
    assert_eq!(column_node(&nodes, "accounts.plain").detail, "boolean");
    assert_absent(&nodes, "legacy_users.id");
    assert_absent(&nodes, "accounts.email");
    assert_absent(&nodes, "accounts.id");
}

#[test]
fn diesel_table_macro_comments_and_malformed_content_are_safe() {
    let src = r#"
table! {
    // a comment with a stray { and , arrow ->
    users (id) {
        id -> Int4, // primary key
        /* block comment with -> Fake and } */
        name -> Text,
        note -> Nullable<Text>, // trailing comment
    }
}
"#;
    let nodes = extract_file("src/schema.rs", src);
    assert_eq!(column_node(&nodes, "users.id").detail, "number");
    assert_eq!(column_node(&nodes, "users.name").detail, "string");
    assert_eq!(column_node(&nodes, "users.note").detail, "string | null");
    assert_absent(&nodes, "users.Fake");
    assert_absent(&nodes, "users.primary");
    // Malformed content must not panic.
    let broken = "table! { users (id) { id -> Nullable< }}}}";
    let _ = extract_file("src/broken.rs", broken);
    let broken2 = "table! {";
    let _ = extract_file("src/broken2.rs", broken2);
}

#[test]
fn diesel_table_macro_line_numbers_and_table_mismatch_matches_sql() {
    let src = "diesel::table! {\n    widgets (id) {\n        id -> Int4,\n        label -> Nullable<Text>,\n    }\n}\n";
    let nodes = extract_file("src/schema.rs", src);
    assert_eq!(column_node(&nodes, "widgets.id").line, 3);
    assert_eq!(column_node(&nodes, "widgets.label").line, 4);
}

#[test]
fn diesel_and_sql_migration_columns_align_end_to_end() {
    let sql = r#"
CREATE TABLE invoices (
  id SERIAL PRIMARY KEY,
  customer_email VARCHAR(255) NOT NULL,
  total_cents BIGINT NOT NULL,
  memo TEXT
);
"#;
    let diesel = r#"
table! {
    invoices (id) {
        id -> Int4,
        customer_email -> Varchar,
        total_cents -> Int8,
        memo -> Nullable<Text>,
    }
}
"#;
    let mut nodes = extract_file("db/migrations/001.sql", sql);
    nodes.extend(extract_file("src/schema.rs", diesel));
    for col in [
        "invoices.id",
        "invoices.customer_email",
        "invoices.total_cents",
        "invoices.memo",
    ] {
        let count = column_names(&nodes).iter().filter(|n| **n == col).count();
        assert_eq!(count, 2, "expected SQL and Diesel to both define `{col}`");
    }
    let rust_memo = nodes
        .iter()
        .find(|n| n.kind == NodeKind::Column && n.name == "invoices.memo" && n.lang == "rust")
        .expect("diesel memo");
    assert_eq!(rust_memo.detail, "string | null");
}

#[test]
fn diesel_table_macro_seam_ignore_suppresses_table_and_column() {
    let src = r#"
table! {
    // seam-ignore
    internal_audit (id) {
        id -> Int4,
        secret -> Text,
    }
}

table! {
    users (id) {
        id -> Int4,
        password_hash -> Text, // seam-ignore
        // seam-ignore
        reset_token -> Nullable<Text>,
        email -> Varchar,
    }
}
"#;
    let nodes = extract_file("src/schema.rs", src);
    assert_absent(&nodes, "internal_audit.id");
    assert_absent(&nodes, "internal_audit.secret");
    assert_eq!(column_node(&nodes, "users.id").detail, "number");
    assert_eq!(column_node(&nodes, "users.email").detail, "string");
    assert_absent(&nodes, "users.password_hash");
    assert_absent(&nodes, "users.reset_token");
}

#[test]
fn sea_orm_entity_model_columns_and_nullability() {
    let src = r#"
use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "orders")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub customer_email: String,
    pub total_cents: i64,
    pub paid: bool,
    pub created_at: DateTimeWithTimeZone,
    pub external_id: Uuid,
    pub note: Option<String>,
    pub discount: Option<f64>,
    pub metadata: Json,
    pub tags: Vec<String>,
}
"#;
    let nodes = extract_file("backend/src/entity/order.rs", src);
    assert_eq!(column_node(&nodes, "orders.id").detail, "number");
    assert_eq!(
        column_node(&nodes, "orders.customer_email").detail,
        "string"
    );
    assert_eq!(column_node(&nodes, "orders.total_cents").detail, "number");
    assert_eq!(column_node(&nodes, "orders.paid").detail, "boolean");
    assert_eq!(column_node(&nodes, "orders.created_at").detail, "string");
    assert_eq!(column_node(&nodes, "orders.external_id").detail, "string");
    assert_eq!(column_node(&nodes, "orders.note").detail, "string | null");
    assert_eq!(
        column_node(&nodes, "orders.discount").detail,
        "number | null"
    );
    assert_eq!(column_node(&nodes, "orders.metadata").detail, "object");
    assert_eq!(column_node(&nodes, "orders.tags").detail, "unknown[]");
}

#[test]
fn sea_orm_column_name_and_table_name_overrides() {
    let src = r#"
#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "order_items")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(column_name = "order_id")]
    pub order: i64,
    #[sea_orm(column_name = "sku_code")]
    pub sku: String,
    pub quantity: i32,
}
"#;
    let nodes = extract_file("backend/src/entity/order_item.rs", src);
    assert_eq!(column_node(&nodes, "order_items.order_id").detail, "number");
    assert_eq!(column_node(&nodes, "order_items.sku_code").detail, "string");
    assert_eq!(column_node(&nodes, "order_items.quantity").detail, "number");
    assert_absent(&nodes, "order_items.order");
    assert_absent(&nodes, "order_items.sku");
}

#[test]
fn sea_orm_nullable_attribute_overrides_option_inference() {
    let src = r#"
#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "profiles")]
pub struct Model {
    pub id: i32,
    #[sea_orm(nullable)]
    pub bio: String,
    #[sea_orm(nullable = false)]
    pub nickname: Option<String>,
    #[sea_orm(nullable = true)]
    pub website: Option<String>,
    pub avatar: Option<String>,
}
"#;
    let nodes = extract_file("entity/profile.rs", src);
    assert_eq!(column_node(&nodes, "profiles.bio").detail, "string | null");
    assert_eq!(column_node(&nodes, "profiles.nickname").detail, "string");
    assert_eq!(
        column_node(&nodes, "profiles.website").detail,
        "string | null"
    );
    assert_eq!(
        column_node(&nodes, "profiles.avatar").detail,
        "string | null"
    );
}

#[test]
fn sea_orm_column_type_attr_and_collection_types() {
    let src = r#"
#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "events")]
pub struct Model {
    pub id: i64,
    #[sea_orm(column_type = "Json")]
    pub payload: CustomType,
    #[sea_orm(column_type = "Text")]
    pub description: String,
    pub tags: HashSet<String>,
    pub attrs: HashMap<String, String>,
    pub decimal: Decimal,
    pub active: bool,
}
"#;
    let nodes = extract_file("entity/event.rs", src);
    assert_eq!(column_node(&nodes, "events.payload").detail, "object");
    assert_eq!(column_node(&nodes, "events.description").detail, "string");
    assert_eq!(column_node(&nodes, "events.tags").detail, "unknown[]");
    assert_eq!(column_node(&nodes, "events.attrs").detail, "object");
    assert_eq!(column_node(&nodes, "events.decimal").detail, "number");
    assert_eq!(column_node(&nodes, "events.active").detail, "boolean");
}

#[test]
fn sea_orm_default_table_name_uses_struct_snake_case() {
    let src = r#"
#[derive(DeriveEntityModel)]
pub struct UserProfile {
    pub id: i64,
    pub display_name: String,
}
"#;
    let nodes = extract_file("entity/user_profile.rs", src);
    assert_eq!(column_node(&nodes, "user_profile.id").detail, "number");
    assert_eq!(
        column_node(&nodes, "user_profile.display_name").detail,
        "string"
    );
}

#[test]
fn sea_orm_seam_ignore_and_ignore_attribute() {
    let src = r#"
#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "secrets")]
pub struct Model {
    pub id: i64,
    pub password_hash: String, // seam-ignore
    #[sea_orm(ignore)]
    pub computed: String,
    // seam-ignore
    #[sea_orm(column_name = "legacy_token")]
    pub token: Option<String>,
    pub email: String,
}

// seam-ignore
#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "internal")]
pub struct Internal {
    pub id: i64,
}
"#;
    let nodes = extract_file("entity/secret.rs", src);
    assert_eq!(column_node(&nodes, "secrets.id").detail, "number");
    assert_eq!(column_node(&nodes, "secrets.email").detail, "string");
    assert_absent(&nodes, "secrets.password_hash");
    assert_absent(&nodes, "secrets.computed");
    assert_absent(&nodes, "secrets.legacy_token");
    assert_absent(&nodes, "secrets.token");
    assert_absent(&nodes, "internal.id");
}

#[test]
fn sea_orm_multiple_entities_and_qualified_derive() {
    let src = r#"
#[derive(Clone, Debug, sea_orm::DeriveEntityModel)]
#[sea_orm(table_name = "users")]
pub struct User {
    pub id: i64,
    pub email: String,
}

#[derive(Debug, DeriveEntityModel)]
#[sea_orm(table_name = "sessions")]
pub struct Session {
    pub id: String,
    pub user_id: i64,
    pub expires_at: Option<DateTime>,
}
"#;
    let nodes = extract_file("entity/all.rs", src);
    assert_eq!(column_node(&nodes, "users.id").detail, "number");
    assert_eq!(column_node(&nodes, "users.email").detail, "string");
    assert_eq!(column_node(&nodes, "sessions.id").detail, "string");
    assert_eq!(column_node(&nodes, "sessions.user_id").detail, "number");
    assert_eq!(
        column_node(&nodes, "sessions.expires_at").detail,
        "string | null"
    );
}

#[test]
fn sea_orm_attributes_spanning_lines_and_seam_ignore_on_field_line() {
    let src = r#"
#[derive(DeriveEntityModel)]
#[sea_orm(
    table_name = "line_items",
    comment = "order line items"
)]
pub struct Model {
    #[sea_orm(
        primary_key,
        auto_increment = false
    )]
    pub id: i64,
    #[sea_orm(column_name = "order_id")]
    pub order_id: i64,
    pub label: String,
}
"#;
    let nodes = extract_file("entity/line_item.rs", src);
    assert_eq!(column_node(&nodes, "line_items.order_id").detail, "number");
    assert_eq!(column_node(&nodes, "line_items.label").detail, "string");
    assert_eq!(column_node(&nodes, "line_items.id").detail, "number");
}

#[test]
fn serde_rename_all_camel_and_pascal_styles() {
    let camel = r#"
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: u64,
    pub first_name: String,
    pub created_at: String,
}
"#;
    let nodes = extract_file("src/user.rs", camel);
    assert_eq!(rust_field(&nodes, "User.id").detail, "u64");
    assert_eq!(rust_field(&nodes, "User.firstName").detail, "String");
    assert_eq!(rust_field(&nodes, "User.createdAt").detail, "String");
    assert_absent(&nodes, "User.first_name");

    let pascal = r#"
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Profile {
    pub user_name: String,
    pub is_active: bool,
}
"#;
    let nodes = extract_file("src/profile.rs", pascal);
    assert_eq!(rust_field(&nodes, "Profile.UserName").detail, "String");
    assert_eq!(rust_field(&nodes, "Profile.IsActive").detail, "bool");
}

#[test]
fn serde_rename_all_snake_kebab_and_screaming_styles() {
    let snake = r#"
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Order {
    pub orderId: String,
    pub totalCents: i64,
}
"#;
    let nodes = extract_file("src/order.rs", snake);
    assert_eq!(rust_field(&nodes, "Order.order_id").detail, "String");
    assert_eq!(rust_field(&nodes, "Order.total_cents").detail, "i64");

    let kebab = r#"
#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct Event {
    pub event_type: String,
    pub created_at: String,
}
"#;
    let nodes = extract_file("src/event.rs", kebab);
    assert_eq!(rust_field(&nodes, "Event.event-type").detail, "String");
    assert_eq!(rust_field(&nodes, "Event.created-at").detail, "String");

    let screaming = r#"
#[derive(Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct Flag {
    pub feature_name: String,
    pub is_enabled: bool,
}
"#;
    let nodes = extract_file("src/flag.rs", screaming);
    assert_eq!(rust_field(&nodes, "Flag.FEATURE_NAME").detail, "String");
    assert_eq!(rust_field(&nodes, "Flag.IS_ENABLED").detail, "bool");

    let screaming_kebab = r#"
#[derive(Serialize)]
#[serde(rename_all = "SCREAMING-KEBAB-CASE")]
pub struct Metric {
    pub metric_name: String,
}
"#;
    let nodes = extract_file("src/metric.rs", screaming_kebab);
    assert_eq!(rust_field(&nodes, "Metric.METRIC-NAME").detail, "String");
}

#[test]
fn serde_rename_all_lowercase_and_uppercase_styles() {
    let lower = r#"
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
pub struct Tag {
    pub tag_name: String,
    pub display_order: u32,
}
"#;
    let nodes = extract_file("src/tag.rs", lower);
    assert_eq!(rust_field(&nodes, "Tag.tagname").detail, "String");
    assert_eq!(rust_field(&nodes, "Tag.displayorder").detail, "u32");

    let upper = r#"
#[derive(Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub struct Code {
    pub code_value: String,
}
"#;
    let nodes = extract_file("src/code.rs", upper);
    assert_eq!(rust_field(&nodes, "Code.CODEVALUE").detail, "String");
}

#[test]
fn serde_field_rename_overrides_container_rename_all() {
    let src = r#"
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: u64,
    #[serde(rename = "email_address")]
    pub email: String,
    #[serde(rename(serialize = "phoneNumber", deserialize = "phone_number"))]
    pub phone: String,
}
"#;
    let nodes = extract_file("src/user.rs", src);
    assert_eq!(rust_field(&nodes, "User.id").detail, "u64");
    assert_eq!(rust_field(&nodes, "User.email_address").detail, "String");
    assert_eq!(rust_field(&nodes, "User.phoneNumber").detail, "String");
    assert_absent(&nodes, "User.email");
    assert_absent(&nodes, "User.phone");
}

#[test]
fn serde_rename_all_directional_attributes() {
    let src = r#"
#[derive(Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub struct Payload {
    pub first_name: String,
}
"#;
    let nodes = extract_file("src/payload.rs", src);
    assert_eq!(rust_field(&nodes, "Payload.firstName").detail, "String");
}

#[test]
fn serde_skip_and_skip_serializing_suppress_fields() {
    let src = r#"
#[derive(Serialize)]
pub struct Account {
    pub id: u64,
    #[serde(skip)]
    pub internal_note: String,
    #[serde(skip_serializing)]
    pub password_hash: String,
    #[serde(skip_deserializing)]
    pub legacy_flag: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub email: String,
}
"#;
    let nodes = extract_file("src/account.rs", src);
    assert_eq!(rust_field(&nodes, "Account.id").detail, "u64");
    assert_eq!(rust_field(&nodes, "Account.email").detail, "String");
    assert_eq!(
        rust_field(&nodes, "Account.nickname").detail,
        "Option<String>"
    );
    assert_absent(&nodes, "Account.internal_note");
    assert_absent(&nodes, "Account.password_hash");
    assert_absent(&nodes, "Account.legacy_flag");
}

#[test]
fn serde_skip_and_rename_combined_in_one_attribute() {
    let src = r#"
#[derive(Serialize)]
pub struct Token {
    pub id: String,
    #[serde(rename = "refreshToken", skip_serializing)]
    pub refresh: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
}
"#;
    let nodes = extract_file("src/token.rs", src);
    assert_eq!(rust_field(&nodes, "Token.id").detail, "String");
    assert_eq!(rust_field(&nodes, "Token.scopes").detail, "Vec<String>");
    assert_absent(&nodes, "Token.refreshToken");
    assert_absent(&nodes, "Token.refresh");
}

#[test]
fn serde_flatten_promotes_local_struct_fields() {
    let src = r#"
#[derive(Serialize)]
pub struct Pagination {
    #[serde(rename = "currentPage")]
    pub page: u32,
    pub per_page: u32,
}

#[derive(Serialize)]
pub struct PaginatedUsers {
    pub items: Vec<String>,
    #[serde(flatten)]
    pub pagination: Pagination,
}
"#;
    let nodes = extract_file("src/pagination.rs", src);
    assert_eq!(
        rust_field(&nodes, "PaginatedUsers.items").detail,
        "Vec<String>"
    );
    assert_eq!(
        rust_field(&nodes, "PaginatedUsers.currentPage").detail,
        "u32"
    );
    assert_eq!(rust_field(&nodes, "PaginatedUsers.per_page").detail, "u32");
    assert_absent(&nodes, "PaginatedUsers.pagination");
}

#[test]
fn serde_flatten_respects_inner_rename_all_and_nested_flatten() {
    let src = r#"
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Audit {
    pub created_at: String,
    pub updated_by: String,
}

#[derive(Serialize)]
pub struct Meta {
    #[serde(flatten)]
    pub audit: Audit,
    pub trace_id: String,
}

#[derive(Serialize)]
pub struct Order {
    pub id: u64,
    #[serde(flatten)]
    pub meta: Meta,
}
"#;
    let nodes = extract_file("src/order.rs", src);
    assert_eq!(rust_field(&nodes, "Order.id").detail, "u64");
    assert_eq!(rust_field(&nodes, "Order.createdAt").detail, "String");
    assert_eq!(rust_field(&nodes, "Order.updatedBy").detail, "String");
    assert_eq!(rust_field(&nodes, "Order.trace_id").detail, "String");
    assert_absent(&nodes, "Order.meta");
    assert_absent(&nodes, "Order.created_at");
}

#[test]
fn serde_flatten_direct_field_shadows_promoted_field() {
    let src = r#"
#[derive(Serialize)]
pub struct Base {
    pub id: u64,
    pub email: String,
}

#[derive(Serialize)]
pub struct User {
    #[serde(flatten)]
    pub base: Base,
    pub id: String,
}
"#;
    let nodes = extract_file("src/user.rs", src);
    assert_eq!(rust_field(&nodes, "User.id").detail, "String");
    assert_eq!(rust_field(&nodes, "User.email").detail, "String");
    let ids: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && n.name == "User.id")
        .collect();
    assert_eq!(ids.len(), 1);
}

#[test]
fn serde_flatten_map_external_and_cyclic_types_are_safe() {
    let src = r#"
use std::collections::HashMap;

#[derive(Serialize)]
pub struct NodeA {
    #[serde(flatten)]
    pub b: NodeB,
    pub a: String,
}

#[derive(Serialize)]
pub struct NodeB {
    #[serde(flatten)]
    pub a: NodeA,
    pub b: String,
}

#[derive(Serialize)]
pub struct ExtraFields {
    #[serde(flatten)]
    pub extra: HashMap<String, String>,
    #[serde(flatten)]
    pub external: external::Pagination,
    pub id: u64,
}
"#;
    let nodes = extract_file("src/flat.rs", src);
    assert!(rust_json_names(&nodes).contains(&"NodeA.a"));
    assert!(rust_json_names(&nodes).contains(&"NodeA.b"));
    assert!(rust_json_names(&nodes).contains(&"NodeB.b"));
    assert!(rust_json_names(&nodes).contains(&"NodeB.a"));
    assert_eq!(rust_field(&nodes, "ExtraFields.id").detail, "u64");
    assert_absent(&nodes, "ExtraFields.extra");
    assert_absent(&nodes, "ExtraFields.external");
}

#[test]
fn serde_option_vec_and_validator_attributes() {
    let src = r#"
use serde::{Deserialize, Serialize};
use validator::Validate;

#[derive(Debug, Deserialize, Serialize, Validate)]
pub struct CreateOrder {
    #[validate(length(min = 1, max = 100))]
    #[serde(rename = "customerName")]
    pub customer_name: String,
    #[validate(email)]
    pub email: String,
    #[validate(range(min = 1))]
    pub quantity: u32,
    pub tags: Option<Vec<String>>,
    pub lines: Vec<OrderLine>,
}
"#;
    let nodes = extract_file("src/order.rs", src);
    assert_eq!(
        rust_field(&nodes, "CreateOrder.customerName").detail,
        "String"
    );
    assert_eq!(rust_field(&nodes, "CreateOrder.email").detail, "String");
    assert_eq!(rust_field(&nodes, "CreateOrder.quantity").detail, "u32");
    assert_eq!(
        rust_field(&nodes, "CreateOrder.tags").detail,
        "Option<Vec<String>>"
    );
    assert_eq!(
        rust_field(&nodes, "CreateOrder.lines").detail,
        "Vec<OrderLine>"
    );
    assert!(nodes.iter().all(|n| !n.name.contains("validate")));
    use seam_core::ir::CanonicalType;
    assert_eq!(
        CanonicalType::from_rust(&rust_field(&nodes, "CreateOrder.tags").detail),
        CanonicalType::Array
    );
}

#[test]
fn validator_only_struct_fields_are_extracted() {
    let src = r#"
use validator::Validate;

#[derive(Validate)]
pub struct UpdateProfile {
    #[validate(length(min = 2))]
    pub display_name: String,
    #[validate(range(min = 0, max = 150))]
    pub age: Option<u8>,
}
"#;
    let nodes = extract_file("src/update.rs", src);
    assert_eq!(
        rust_field(&nodes, "UpdateProfile.display_name").detail,
        "String"
    );
    assert_eq!(rust_field(&nodes, "UpdateProfile.age").detail, "Option<u8>");
}

#[test]
fn serde_container_rename_changes_struct_prefix_and_marker() {
    let src = r#"
#[derive(Serialize)]
#[serde(rename = "OrderDto")]
pub struct Order {
    pub id: u64,
}
"#;
    let nodes = extract_file("src/order.rs", src);
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::JsonField && n.name == "OrderDto" && n.shape == "struct"));
    assert_eq!(rust_field(&nodes, "OrderDto.id").detail, "u64");
    assert_absent(&nodes, "Order.id");
}

#[test]
fn serde_doc_comments_multiline_attributes_and_generics() {
    let src = r#"
/// Wire payload for <T>.
#[derive(Debug, Clone, Serialize)]
#[serde(
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub struct Page<T> {
    /// First item.
    #[serde(rename = "pagination")]
    #[validate(nested)]
    pub meta: Option<Pagination>,
    pub item_count: usize,
    pub data: Vec<T>,
}
"#;
    let nodes = extract_file("src/page.rs", src);
    assert_eq!(
        rust_field(&nodes, "Page.pagination").detail,
        "Option<Pagination>"
    );
    assert_eq!(rust_field(&nodes, "Page.itemCount").detail, "usize");
    assert_eq!(rust_field(&nodes, "Page.data").detail, "Vec<T>");
}

#[test]
fn serde_seam_ignore_suppresses_structs_fields_and_flattened_fields() {
    let src = r#"
#[derive(Serialize)]
pub struct Hidden {
    pub id: u64,
}

// seam-ignore
#[derive(Serialize)]
pub struct InternalOnly {
    pub secret: String,
}

#[derive(Serialize)]
pub struct Visible {
    pub id: u64,
    pub password_hash: String, // seam-ignore
    // seam-ignore
    #[serde(rename = "token")]
    pub access_token: String,
    #[serde(flatten)]
    pub hidden: Hidden,
    pub email: String,
}
"#;
    let nodes = extract_file("src/visible.rs", src);
    assert_eq!(rust_field(&nodes, "Visible.id").detail, "u64");
    assert_eq!(rust_field(&nodes, "Visible.email").detail, "String");
    assert_eq!(rust_field(&nodes, "Hidden.id").detail, "u64");
    assert_absent(&nodes, "InternalOnly.secret");
    assert_absent(&nodes, "Visible.password_hash");
    assert_absent(&nodes, "Visible.token");
    assert_absent(&nodes, "Visible.secret");
}

#[test]
fn serde_plain_rust_structs_without_serde_or_validate_are_skipped() {
    let src = r#"
pub struct InternalState {
    pub count: u64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    pub value: i32,
}
"#;
    let nodes = extract_file("src/internal.rs", src);
    assert!(nodes.iter().all(|n| n.kind != NodeKind::JsonField));
}

#[test]
fn serde_struct_and_free_functions_keep_routes_env_sql_working() {
    let src = r#"
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthResponse {
    pub service_name: String,
    pub uptime_seconds: u64,
}

#[get("/health")]
async fn health() -> Json<HealthResponse> {}

pub fn check() {
    let key = std::env::var("HEALTH_TOKEN");
    let _ = key;
}
"#;
    let nodes = extract_file("src/health.rs", src);
    assert_eq!(
        rust_field(&nodes, "HealthResponse.serviceName").detail,
        "String"
    );
    assert_eq!(
        rust_field(&nodes, "HealthResponse.uptimeSeconds").detail,
        "u64"
    );
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::EnvRead && n.name == "HEALTH_TOKEN"));
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::Route && n.name == "GET /health"));
}

// ---------------------------------------------------------------------------
// JSON Schema (Draft-07 / 2019-09 / 2020-12) and Avro .avsc extractors
// ---------------------------------------------------------------------------

fn schema_field<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing schema node `{name}`; got: {:?}",
                nodes
                    .iter()
                    .filter(|n| n.kind == NodeKind::JsonField)
                    .map(|n| &n.name)
                    .collect::<Vec<_>>()
            )
        })
}

#[test]
fn json_schema_draft07_definitions_required_optionality() {
    let src = r##"{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "definitions": {
    "User": {
      "type": "object",
      "required": ["id", "email"],
      "properties": {
        "id": { "type": "integer" },
        "email": { "type": "string" },
        "nickname": { "type": "string" }
      }
    }
  }
}"##;
    let nodes = extract_file("schemas/user.schema.json", src);
    let marker = schema_field(&nodes, "User");
    assert_eq!(marker.shape, "schema");
    assert_eq!(marker.detail, "object");
    assert_eq!(schema_field(&nodes, "User.id").detail, "number");
    assert_eq!(schema_field(&nodes, "User.email").detail, "string");
    assert_eq!(
        schema_field(&nodes, "User.nickname").detail,
        "string | null"
    );
    assert!(nodes
        .iter()
        .all(|n| n.lang == "json_schema" && n.kind == NodeKind::JsonField));
}

#[test]
fn json_schema_draft2020_12_defs_scalars_and_collections() {
    let src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "Order": {
      "type": "object",
      "required": ["id", "total", "active", "tags", "meta"],
      "properties": {
        "id": { "type": "integer" },
        "total": { "type": "number" },
        "active": { "type": "boolean" },
        "tags": { "type": "array", "items": { "type": "string" } },
        "meta": { "type": "object" },
        "note": { "type": "string" }
      }
    }
  }
}"##;
    let nodes = extract_file("contracts/order.json", src);
    assert_eq!(schema_field(&nodes, "Order").detail, "object");
    assert_eq!(schema_field(&nodes, "Order.id").detail, "number");
    assert_eq!(schema_field(&nodes, "Order.total").detail, "number");
    assert_eq!(schema_field(&nodes, "Order.active").detail, "boolean");
    assert_eq!(schema_field(&nodes, "Order.tags").detail, "unknown[]");
    assert_eq!(schema_field(&nodes, "Order.meta").detail, "object");
    assert_eq!(schema_field(&nodes, "Order.note").detail, "string | null");
    assert!(nodes.iter().all(|n| n.lang == "json_schema"));
}

#[test]
fn json_schema_root_title_properties_and_enum() {
    let src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Customer",
  "type": "object",
  "required": ["id"],
  "properties": {
    "id": { "type": "string" },
    "tier": { "enum": ["free", "pro"] },
    "address": {
      "type": "object",
      "required": ["city"],
      "properties": { "city": { "type": "string" } }
    }
  }
}"##;
    let nodes = extract_file("schemas/customer.schema.json", src);
    assert_eq!(schema_field(&nodes, "Customer").shape, "schema");
    assert_eq!(schema_field(&nodes, "Customer").detail, "object");
    assert_eq!(schema_field(&nodes, "Customer.id").detail, "string");
    assert_eq!(
        schema_field(&nodes, "Customer.tier").detail,
        "string | null"
    );
    assert_eq!(
        schema_field(&nodes, "Customer.address").detail,
        "object | null"
    );
    assert_absent(&nodes, "schemas.customer");
}

#[test]
fn json_schema_root_names_from_id_and_filename() {
    let id_src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://example.com/schemas/Invoice.json",
  "type": "object",
  "required": ["amount"],
  "properties": { "amount": { "type": "number" } }
}"##;
    let nodes = extract_file("whatever.json", id_src);
    assert_eq!(schema_field(&nodes, "Invoice").detail, "object");
    assert_eq!(schema_field(&nodes, "Invoice.amount").detail, "number");

    let file_src = r##"{
  "properties": { "id": { "type": "integer" } },
  "required": ["id"]
}"##;
    let nodes = extract_file("schemas/order.schema.json", file_src);
    assert_eq!(schema_field(&nodes, "order").detail, "object");
    assert_eq!(schema_field(&nodes, "order.id").detail, "number");
}

#[test]
fn json_schema_type_arrays_encode_nullability() {
    let src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "Thing": {
      "type": "object",
      "required": ["a", "b", "c"],
      "properties": {
        "a": { "type": ["string", "null"] },
        "b": { "type": ["integer", "null"] },
        "c": { "type": ["boolean", "null"] },
        "d": { "type": ["string", "null"] }
      }
    }
  }
}"##;
    let nodes = extract_file("schemas/thing.schema.json", src);
    assert_eq!(schema_field(&nodes, "Thing.a").detail, "string | null");
    assert_eq!(schema_field(&nodes, "Thing.b").detail, "number | null");
    assert_eq!(schema_field(&nodes, "Thing.c").detail, "boolean | null");
    assert_eq!(schema_field(&nodes, "Thing.d").detail, "string | null");
}

#[test]
fn json_schema_enum_inference_and_nullable_enum() {
    let src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "Order": {
      "type": "object",
      "required": ["status", "maybe_status", "priority", "flag"],
      "properties": {
        "status": { "enum": ["pending", "paid"] },
        "maybe_status": { "enum": ["pending", null] },
        "priority": { "enum": [1, 2, 3] },
        "flag": { "enum": [true, false] }
      }
    }
  }
}"##;
    let nodes = extract_file("schemas/order.schema.json", src);
    assert_eq!(schema_field(&nodes, "Order.status").detail, "string");
    assert_eq!(
        schema_field(&nodes, "Order.maybe_status").detail,
        "string | null"
    );
    assert_eq!(schema_field(&nodes, "Order.priority").detail, "number");
    assert_eq!(schema_field(&nodes, "Order.flag").detail, "boolean");
}

#[test]
fn json_schema_format_normalization() {
    let src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "Formats": {
      "type": "object",
      "required": ["id", "created", "email", "count", "ratio", "only_uuid", "only_int"],
      "properties": {
        "id": { "type": "string", "format": "uuid" },
        "created": { "type": "string", "format": "date-time" },
        "email": { "type": "string", "format": "email" },
        "count": { "type": "integer", "format": "int64" },
        "ratio": { "type": "number", "format": "double" },
        "only_uuid": { "format": "uuid" },
        "only_int": { "format": "int64" }
      }
    }
  }
}"##;
    let nodes = extract_file("schemas/formats.schema.json", src);
    for field in ["id", "created", "email", "only_uuid"] {
        assert_eq!(
            schema_field(&nodes, &format!("Formats.{field}")).detail,
            "string"
        );
    }
    for field in ["count", "ratio", "only_int"] {
        assert_eq!(
            schema_field(&nodes, &format!("Formats.{field}")).detail,
            "number"
        );
    }
}

#[test]
fn json_schema_refs_preserve_target_names() {
    let src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "Address": {
      "type": "object",
      "required": ["city"],
      "properties": { "city": { "type": "string" } }
    },
    "Order": {
      "type": "object",
      "required": ["id", "address"],
      "properties": {
        "id": { "type": "integer" },
        "address": { "$ref": "#/$defs/Address" },
        "billing_address": { "$ref": "#/$defs/Address" }
      }
    }
  }
}"##;
    let nodes = extract_file("schemas/order.schema.json", src);
    assert_eq!(schema_field(&nodes, "Order.address").detail, "Address");
    assert_eq!(
        schema_field(&nodes, "Order.billing_address").detail,
        "Address | null"
    );
    assert_eq!(schema_field(&nodes, "Address.city").detail, "string");
}

#[test]
fn json_schema_allof_merges_refs_and_inline_properties() {
    let src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "Base": {
      "type": "object",
      "required": ["id"],
      "properties": { "id": { "type": "integer" } }
    },
    "Audited": {
      "type": "object",
      "properties": { "created_at": { "type": "string" } }
    },
    "User": {
      "allOf": [
        { "$ref": "#/$defs/Base" },
        { "$ref": "#/$defs/Audited" },
        {
          "type": "object",
          "required": ["email"],
          "properties": {
            "email": { "type": "string" },
            "nickname": { "type": "string" }
          }
        }
      ]
    }
  }
}"##;
    let nodes = extract_file("schemas/user.schema.json", src);
    assert_eq!(schema_field(&nodes, "User").detail, "object");
    assert_eq!(schema_field(&nodes, "User.id").detail, "number");
    assert_eq!(schema_field(&nodes, "User.email").detail, "string");
    assert_eq!(
        schema_field(&nodes, "User.created_at").detail,
        "string | null"
    );
    assert_eq!(
        schema_field(&nodes, "User.nickname").detail,
        "string | null"
    );
}

#[test]
fn json_schema_seam_ignore_on_definitions_and_properties() {
    let src = r##"{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "definitions": {
    "Visible": {
      "type": "object",
      "required": ["id", "email"],
      "properties": {
        // seam-ignore
        "internal_token": { "type": "string" },
        "id": { "type": "integer" },
        "password_hash": { "type": "string" }, // seam-ignore
        /* seam-ignore */
        "salt": { "type": "string" },
        "email": { "type": "string" }
      }
    },
    // seam-ignore
    "Hidden": {
      "type": "object",
      "properties": { "secret": { "type": "string" } }
    }
  }
}"##;
    let nodes = extract_file("schemas/visible.schema.json", src);
    assert_eq!(schema_field(&nodes, "Visible.id").detail, "number");
    assert_eq!(schema_field(&nodes, "Visible.email").detail, "string");
    assert_absent(&nodes, "Visible.internal_token");
    assert_absent(&nodes, "Visible.password_hash");
    assert_absent(&nodes, "Visible.salt");
    assert_absent(&nodes, "Hidden");
    assert_absent(&nodes, "Hidden.secret");
}

#[test]
fn json_schema_non_object_markers_and_special_property_names() {
    let src = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "Status": { "type": "string", "enum": ["a", "b"] },
    "Tags": { "type": "array", "items": { "type": "string" } },
    "Count": { "type": "integer" },
    "Payload": {
      "type": "object",
      "required": ["user-id", "display.name", "quote\"key", "unicode_\u00e9"],
      "properties": {
        "user-id": { "type": "string" },
        "display.name": { "type": "string" },
        "quote\"key": { "type": "string" },
        "unicode_\u00e9": { "type": "string" }
      }
    }
  }
}"##;
    let nodes = extract_file("schemas/payload.schema.json", src);
    assert_eq!(schema_field(&nodes, "Status").detail, "string");
    assert_eq!(schema_field(&nodes, "Tags").detail, "unknown[]");
    assert_eq!(schema_field(&nodes, "Count").detail, "number");
    assert_eq!(schema_field(&nodes, "Payload").detail, "object");
    for field in ["user-id", "display.name", "quote\"key", "unicode_é"] {
        assert_eq!(
            schema_field(&nodes, &format!("Payload.{field}")).detail,
            "string"
        );
    }
}

#[test]
fn json_schema_anyof_oneof_nullability_and_legacy_id() {
    let src = r##"{
  "id": "https://example.com/schemas/legacy.json",
  "type": "object",
  "required": ["a", "b", "c"],
  "properties": {
    "a": { "anyOf": [{ "type": "string" }, { "type": "null" }] },
    "b": { "oneOf": [{ "type": "integer" }, { "type": "null" }] },
    "c": { "oneOf": [{ "type": "string" }, { "type": "integer" }] }
  }
}"##;
    let nodes = extract_file("contracts/legacy.schema.json", src);
    assert_eq!(schema_field(&nodes, "legacy").detail, "object");
    assert_eq!(schema_field(&nodes, "legacy.a").detail, "string | null");
    assert_eq!(schema_field(&nodes, "legacy.b").detail, "number | null");
    assert_eq!(schema_field(&nodes, "legacy.c").detail, "unknown");
}

#[test]
fn json_schema_handles_detection_and_priority() {
    let schema_body =
        r##"{"type":"object","required":["id"],"properties":{"id":{"type":"integer"}}}"##;
    let suffix = extract_file("api/order.schema.json", schema_body);
    assert_eq!(schema_field(&suffix, "order.id").detail, "number");

    let declared = r##"{"$schema":"https://json-schema.org/draft/2020-12/schema","title":"Thing","type":"object","required":["id"],"properties":{"id":{"type":"string"}}}"##;
    let by_content = extract_file("contracts/thing.json", declared);
    assert_eq!(schema_field(&by_content, "Thing.id").detail, "string");

    let path_hint =
        r##"{"title":"PathThing","properties":{"id":{"type":"number"}},"required":["id"]}"##;
    let by_path = extract_file("schema/path_thing.json", path_hint);
    assert_eq!(schema_field(&by_path, "PathThing.id").detail, "number");

    let package = r##"{"name":"pkg","properties":{"private":true}}"##;
    assert!(extract_file("package.json", package).is_empty());

    let openapi = r##"{
  "openapi": "3.0.0",
  "info": {"title": "x", "version": "1"},
  "components": {"schemas": {"User": {"type": "object", "properties": {"id": {"type": "integer"}}}}}
}"##;
    let nodes = extract_file("openapi.json", openapi);
    assert!(nodes.iter().all(|n| n.lang == "openapi"));
}

#[test]
fn json_schema_malformed_and_truncated_inputs_do_not_panic() {
    let malformed = [
        "",
        "{",
        "{\"$defs\": {",
        "[]",
        "null",
        "\"just a string\"",
        "{\"type\": \"object\", \"properties\": {\"a\": }}",
        "{\"$schema\":\"http://json-schema.org/draft-07/schema#\", \"definitions\": {\"X\": {\"type\": \"string\"}",
        "{\"a\": \"\\uD800\"}",
        "{\"a\": \"\\uZZZZ\"}",
        "{\"a\": 1e}",
        "{\"$schema\":\"http://json-schema.org/draft-07/schema#\"} trailing",
        "{\"a\": /* unterminated comment",
        "{\"a\": // line comment with no newline",
    ];
    for input in malformed {
        let nodes = extract_file("broken.schema.json", input);
        assert!(
            nodes.iter().all(|n| n.kind == NodeKind::JsonField),
            "unexpected node kinds for malformed input"
        );
    }
    let deep_list = format!(
        "{{\"$defs\":{{\"Deep\":{{\"type\":\"array\",\"items\":{}}}}}",
        "[".repeat(200)
    );
    let _ = extract_file("deep.schema.json", &deep_list);
    let deep_obj = format!("{}{}", "{".repeat(300), "}".repeat(300));
    let _ = extract_file("deep.schema.json", &deep_obj);
}

#[test]
fn avro_record_primitives_and_logical_types() {
    let src = r##"{
  "type": "record",
  "name": "Order",
  "namespace": "com.example",
  "fields": [
    { "name": "id", "type": "long" },
    { "name": "name", "type": "string" },
    { "name": "raw", "type": "bytes" },
    { "name": "price", "type": "double" },
    { "name": "qty", "type": "int" },
    { "name": "active", "type": "boolean" },
    { "name": "created_at", "type": { "type": "long", "logicalType": "timestamp-millis" } },
    { "name": "event_id", "type": { "type": "string", "logicalType": "uuid" } },
    { "name": "amount", "type": { "type": "bytes", "logicalType": "decimal", "precision": 10, "scale": 2 } },
    { "name": "birth_date", "type": { "type": "int", "logicalType": "date" } },
    { "name": "elapsed", "type": { "type": "long", "logicalType": "time-micros" } }
  ]
}"##;
    let nodes = extract_file("schemas/order.avsc", src);
    let marker = schema_field(&nodes, "Order");
    assert_eq!(marker.shape, "schema");
    assert_eq!(marker.detail, "object");
    assert!(nodes.iter().all(|n| n.lang == "avro"));
    assert_eq!(schema_field(&nodes, "Order.id").detail, "number");
    assert_eq!(schema_field(&nodes, "Order.name").detail, "string");
    assert_eq!(schema_field(&nodes, "Order.raw").detail, "string");
    assert_eq!(schema_field(&nodes, "Order.price").detail, "number");
    assert_eq!(schema_field(&nodes, "Order.qty").detail, "number");
    assert_eq!(schema_field(&nodes, "Order.active").detail, "boolean");
    assert_eq!(schema_field(&nodes, "Order.created_at").detail, "string");
    assert_eq!(schema_field(&nodes, "Order.event_id").detail, "string");
    assert_eq!(schema_field(&nodes, "Order.amount").detail, "number");
    assert_eq!(schema_field(&nodes, "Order.birth_date").detail, "string");
    assert_eq!(schema_field(&nodes, "Order.elapsed").detail, "string");
}

#[test]
fn avro_union_nullability() {
    let src = r##"{
  "type": "record",
  "name": "User",
  "fields": [
    { "name": "id", "type": "long" },
    { "name": "note", "type": ["null", "string"] },
    { "name": "nickname", "type": ["string", "null"] },
    { "name": "created_at", "type": ["null", { "type": "long", "logicalType": "timestamp-millis" }] },
    { "name": "score", "type": ["double", "null"] },
    { "name": "flex", "type": ["string", "int"] }
  ]
}"##;
    let nodes = extract_file("schemas/user.avsc", src);
    assert_eq!(schema_field(&nodes, "User.id").detail, "number");
    assert_eq!(schema_field(&nodes, "User.note").detail, "string | null");
    assert_eq!(
        schema_field(&nodes, "User.nickname").detail,
        "string | null"
    );
    assert_eq!(
        schema_field(&nodes, "User.created_at").detail,
        "string | null"
    );
    assert_eq!(schema_field(&nodes, "User.score").detail, "number | null");
    assert_eq!(schema_field(&nodes, "User.flex").detail, "string");
}

#[test]
fn avro_nested_records_emitted_and_referenced() {
    let src = r##"{
  "type": "record",
  "name": "Order",
  "fields": [
    { "name": "id", "type": "long" },
    {
      "name": "customer",
      "type": {
        "type": "record",
        "name": "Customer",
        "fields": [
          { "name": "name", "type": "string" },
          { "name": "email", "type": "string" }
        ]
      }
    },
    {
      "name": "items",
      "type": {
        "type": "array",
        "items": {
          "type": "record",
          "name": "LineItem",
          "fields": [
            { "name": "sku", "type": "string" },
            { "name": "qty", "type": "int" }
          ]
        }
      }
    },
    {
      "name": "shipping",
      "type": {
        "type": "map",
        "values": {
          "type": "record",
          "name": "Address",
          "fields": [{ "name": "city", "type": "string" }]
        }
      }
    },
    { "name": "billing", "type": "com.example.Address" }
  ]
}"##;
    let nodes = extract_file("schemas/order.avsc", src);
    assert_eq!(schema_field(&nodes, "Order.id").detail, "number");
    assert_eq!(schema_field(&nodes, "Order.customer").detail, "Customer");
    assert_eq!(schema_field(&nodes, "Order.items").detail, "unknown[]");
    assert_eq!(schema_field(&nodes, "Order.shipping").detail, "object");
    assert_eq!(schema_field(&nodes, "Order.billing").detail, "Address");
    assert_eq!(schema_field(&nodes, "Customer.name").detail, "string");
    assert_eq!(schema_field(&nodes, "Customer.email").detail, "string");
    assert_eq!(schema_field(&nodes, "LineItem.sku").detail, "string");
    assert_eq!(schema_field(&nodes, "LineItem.qty").detail, "number");
    assert_eq!(schema_field(&nodes, "Address.city").detail, "string");
}

#[test]
fn avro_top_level_array_and_qualified_names_use_short_names() {
    let src = r##"[
  {
    "type": "record",
    "name": "com.example.Order",
    "fields": [{ "name": "id", "type": "long" }]
  },
  {
    "type": "record",
    "name": "Customer",
    "fields": [{ "name": "email", "type": "string" }]
  }
]"##;
    let nodes = extract_file("schemas/all.avsc", src);
    assert_eq!(schema_field(&nodes, "Order").shape, "schema");
    assert_eq!(schema_field(&nodes, "Order.id").detail, "number");
    assert_eq!(schema_field(&nodes, "Customer.email").detail, "string");
    assert_absent(&nodes, "com.example.Order");
}

#[test]
fn avro_seam_ignore_on_records_fields_and_nested_records() {
    let src = r##"[
  // seam-ignore
  {
    "type": "record",
    "name": "Internal",
    "fields": [{ "name": "secret", "type": "string" }]
  },
  {
    "type": "record",
    "name": "User",
    "fields": [
      { "name": "id", "type": "long" },
      { "name": "password_hash", "type": "string" }, // seam-ignore
      // seam-ignore
      { "name": "salt", "type": "string" },
      // seam-ignore
      {
        "name": "hidden",
        "type": {
          "type": "record",
          "name": "Hidden",
          "fields": [{ "name": "x", "type": "string" }]
        }
      },
      { "name": "email", "type": "string" }
    ]
  }
]"##;
    // Ignore suppression on a standalone line above the object literal is
    // only attached to the *next* line, so verify the root record and field
    // forms that anchor a single line.
    let nodes = extract_file("schemas/user.avsc", src);
    assert_eq!(schema_field(&nodes, "User.id").detail, "number");
    assert_eq!(schema_field(&nodes, "User.email").detail, "string");
    assert_absent(&nodes, "Internal");
    assert_absent(&nodes, "Internal.secret");
    assert_absent(&nodes, "User.password_hash");
    assert_absent(&nodes, "User.salt");
    assert_absent(&nodes, "User.hidden");
    assert_absent(&nodes, "Hidden");
    assert_absent(&nodes, "Hidden.x");

    // Standalone directive directly above a single-line field object.
    let field_src = r##"{
  "type": "record",
  "name": "Account",
  "fields": [
    { "name": "id", "type": "long" },
    // seam-ignore
    { "name": "password_hash", "type": "string" },
    { "name": "email", "type": "string" }
  ]
}"##;
    let nodes = extract_file("schemas/account.avsc", field_src);
    assert_eq!(schema_field(&nodes, "Account.id").detail, "number");
    assert_eq!(schema_field(&nodes, "Account.email").detail, "string");
    assert_absent(&nodes, "Account.password_hash");
}

#[test]
fn avro_default_null_does_not_add_nullability() {
    let src = r##"{
  "type": "record",
  "name": "Note",
  "doc": "A note",
  "aliases": ["OldNote"],
  "fields": [
    { "name": "body", "type": "string", "default": null, "doc": "ignored" },
    { "name": "title", "type": ["null", "string"], "default": null },
    { "name": "count", "type": "int", "default": 0 }
  ]
}"##;
    let nodes = extract_file("schemas/note.avsc", src);
    assert_eq!(schema_field(&nodes, "Note.body").detail, "string");
    assert_eq!(schema_field(&nodes, "Note.title").detail, "string | null");
    assert_eq!(schema_field(&nodes, "Note.count").detail, "number");
}

#[test]
fn avro_enum_fixed_array_and_map_fields() {
    let src = r##"{
  "type": "record",
  "name": "Payload",
  "fields": [
    { "name": "status", "type": { "type": "enum", "name": "Status", "symbols": ["A", "B"] } },
    { "name": "hash", "type": { "type": "fixed", "name": "MD5", "size": 16 } },
    { "name": "tags", "type": { "type": "array", "items": "string" } },
    { "name": "attrs", "type": { "type": "map", "values": "string" } }
  ]
}"##;
    let nodes = extract_file("schemas/payload.avsc", src);
    assert_eq!(schema_field(&nodes, "Payload.status").detail, "string");
    assert_eq!(schema_field(&nodes, "Payload.hash").detail, "string");
    assert_eq!(schema_field(&nodes, "Payload.tags").detail, "unknown[]");
    assert_eq!(schema_field(&nodes, "Payload.attrs").detail, "object");
}

#[test]
fn avro_unnamed_root_and_malformed_inputs_are_safe() {
    let nodes = extract_file("schemas/broken.avsc", r#"{"type":"record"}"#);
    assert_eq!(schema_field(&nodes, "broken").shape, "schema");
    assert_eq!(schema_field(&nodes, "broken").detail, "object");

    let malformed = [
        "",
        "{",
        "[]",
        "null",
        "{\"type\":\"record\",\"name\":\"Bad\",\"fields\":\"not-an-array\"}",
        "{\"type\":\"record\",\"name\":\"Bad2\",\"fields\":[null,1,{\"type\":\"string\"},{\"name\":42,\"type\":\"string\"},{\"name\":\"ok\"}]}",
        "{\"type\":\"record\",\"name\":\"Bad3\",\"fields\":[{\"name\":\"u\",\"type\":[]},{\"name\":\"weird\",\"type\":{\"type\":\"long\",\"logicalType\":\"custom-thing\"}}]}",
        "{\"type\":\"record\",\"name\":\"Bad4\",\"fields\":[{\"name\":\"n\",\"type\":\"string\"},{\"name\":\"n\",\"type\":\"long\"}]}",
    ];
    for input in malformed {
        let nodes = extract_file("schemas/broken.avsc", input);
        assert!(nodes.iter().all(|n| n.lang == "avro"));
    }

    let bad2 = extract_file("schemas/bad.avsc", malformed[5]);
    assert_eq!(schema_field(&bad2, "Bad2.ok").detail, "unknown");

    let bad3 = extract_file("schemas/bad.avsc", malformed[6]);
    assert_eq!(schema_field(&bad3, "Bad3.u").detail, "unknown");
    assert_eq!(schema_field(&bad3, "Bad3.weird").detail, "number");

    let bad4 = extract_file("schemas/bad.avsc", malformed[7]);
    assert_eq!(schema_field(&bad4, "Bad4.n").detail, "string");
    let n_count = bad4
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && n.name == "Bad4.n")
        .count();
    assert_eq!(n_count, 1);

    let deep = format!(
        "{{\"type\":\"record\",\"name\":\"Deep\",\"fields\":{}",
        "[".repeat(200)
    );
    let _ = extract_file("schemas/deep.avsc", &deep);
    let deep_objects = format!(
        "{}{}",
        "{\"type\":\"record\",\"fields\":[".repeat(80),
        "]}}".repeat(80)
    );
    let _ = extract_file("schemas/deep.avsc", &deep_objects);
}

// ---------------------------------------------------------------------------
// Phase 8: SQL DDL & migration replay hardening
// ---------------------------------------------------------------------------

fn node_named<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    kind: NodeKind,
    name: &str,
    shape: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == kind && n.name == name && n.shape == shape)
        .unwrap_or_else(|| {
            panic!(
                "missing {kind:?} `{name}` ({shape}); got: {:?}",
                nodes
                    .iter()
                    .filter(|n| n.kind == kind)
                    .map(|n| (n.name.as_str(), n.shape.as_str(), n.detail.as_str()))
                    .collect::<Vec<_>>()
            )
        })
}

fn sql_enum_node<'a>(
    nodes: &'a [seam_core::ir::ContractNode],
    name: &str,
    shape: &str,
) -> &'a seam_core::ir::ContractNode {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == name && n.shape == shape)
        .unwrap_or_else(|| {
            panic!(
                "missing SQL enum node `{name}` ({shape}); got: {:?}",
                nodes
                    .iter()
                    .filter(|n| n.kind == NodeKind::JsonField)
                    .map(|n| (n.name.as_str(), n.shape.as_str(), n.detail.as_str()))
                    .collect::<Vec<_>>()
            )
        })
}

#[test]
fn sql_create_type_enum_emits_enum_and_value_nodes() {
    let src = r##"
CREATE TYPE order_status AS ENUM ('pending', 'paid', 'shipped');
"##;
    let nodes = extract_file("migrations/001_types.sql", src);
    let marker = sql_enum_node(&nodes, "order_status", "enum");
    assert_eq!(marker.detail, "pending|paid|shipped");
    assert_eq!(marker.line, 2);
    for (value, line) in [("pending", 2), ("paid", 2), ("shipped", 2)] {
        let node = sql_enum_node(&nodes, &format!("order_status.{value}"), "order_status");
        assert_eq!(node.detail, "enum_value");
        assert_eq!(node.line, line);
    }
    assert!(nodes
        .iter()
        .all(|n| n.lang == "sql" && n.kind == NodeKind::JsonField));
}

#[test]
fn sql_create_type_enum_quoted_labels_and_multiline_values() {
    let src = r##"
CREATE TYPE "mood" AS ENUM (
  'it''s fine',
  'happy',
  'sad'
);
"##;
    let nodes = extract_file("migrations/002_mood.sql", src);
    let marker = sql_enum_node(&nodes, "mood", "enum");
    assert_eq!(marker.detail, "it's fine|happy|sad");
    let esc = sql_enum_node(&nodes, "mood.it's fine", "mood");
    assert_eq!(esc.detail, "enum_value");
    assert_eq!(esc.line, 3);
    assert_eq!(sql_enum_node(&nodes, "mood.happy", "mood").line, 4);
    assert_eq!(sql_enum_node(&nodes, "mood.sad", "mood").line, 5);
}

#[test]
fn sql_create_type_enum_seam_ignore_declaration_and_values() {
    let src = r##"
/* seam-ignore */
CREATE TYPE hidden_kind AS ENUM ('a', 'b');

CREATE TYPE visibility AS ENUM (
  'public',
  'internal', -- seam-ignore
  -- seam-ignore
  'secret',
  'archived'
);
"##;
    let nodes = extract_file("migrations/003_visibility.sql", src);
    assert_absent(&nodes, "hidden_kind");
    assert_absent(&nodes, "hidden_kind.a");
    assert_absent(&nodes, "hidden_kind.b");
    // The enum summary keeps every label, matching proto/graphql conventions,
    // while ignored values produce no `Type.VALUE` nodes.
    let marker = sql_enum_node(&nodes, "visibility", "enum");
    assert_eq!(marker.detail, "public|internal|secret|archived");
    assert!(nodes.iter().any(|n| n.name == "visibility.public"));
    assert!(nodes.iter().any(|n| n.name == "visibility.archived"));
    assert_absent(&nodes, "visibility.internal");
    assert_absent(&nodes, "visibility.secret");
}

#[test]
fn sql_alter_add_column_variants() {
    let src = r##"
CREATE TABLE users (
  id INTEGER PRIMARY KEY
);
ALTER TABLE users ADD COLUMN IF NOT EXISTS email TEXT NOT NULL;
ALTER TABLE users ADD age INTEGER DEFAULT 0;
ALTER TABLE users ADD COLUMN status VARCHAR(16) DEFAULT 'active';
"##;
    let nodes = extract_file("migrations/004_add.sql", src);
    let email = column_node(&nodes, "users.email");
    assert_eq!(email.shape, "present");
    assert_eq!(email.detail, "TEXT NOT NULL");
    assert_eq!(email.line, 5);
    let age = column_node(&nodes, "users.age");
    assert_eq!(age.shape, "present");
    assert_eq!(age.detail, "INTEGER DEFAULT 0");
    let status = column_node(&nodes, "users.status");
    assert_eq!(status.detail, "VARCHAR(16) DEFAULT 'active'");
}

#[test]
fn sql_alter_drop_column_variants_and_constraints_ignored() {
    let src = r##"
CREATE TABLE t (id INT, legacy TEXT, gone BOOLEAN);
ALTER TABLE t DROP COLUMN IF EXISTS legacy;
ALTER TABLE t DROP gone;
ALTER TABLE t DROP CONSTRAINT t_legacy_check;
ALTER TABLE t DROP INDEX idx_gone;
ALTER TABLE t DROP PRIMARY KEY;
"##;
    let nodes = extract_file("migrations/005_drop.sql", src);
    let cols: Vec<(&str, &str)> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .map(|n| (n.name.as_str(), n.shape.as_str()))
        .collect();
    assert!(cols.contains(&("t.id", "present")));
    assert!(cols.contains(&("t.legacy", "dropped")));
    assert!(cols.contains(&("t.gone", "dropped")));
    let dropped: Vec<&str> = cols
        .iter()
        .filter(|(_, shape)| *shape == "dropped")
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(dropped, vec!["t.legacy", "t.gone"]);
    assert_absent(&nodes, "t.constraint");
    assert_absent(&nodes, "t.index");
}

#[test]
fn sql_alter_rename_column_replays_detail() {
    let src = r##"
CREATE TABLE products (
  id INTEGER PRIMARY KEY,
  description TEXT NOT NULL
);
ALTER TABLE products RENAME COLUMN description TO product_description;
"##;
    let nodes = extract_file("migrations/006_rename.sql", src);
    let present = node_named(&nodes, NodeKind::Column, "products.description", "present");
    assert_eq!(present.detail, "TEXT NOT NULL");
    let dropped = node_named(&nodes, NodeKind::Column, "products.description", "dropped");
    assert_eq!(dropped.line, 6);
    let new_col = node_named(
        &nodes,
        NodeKind::Column,
        "products.product_description",
        "present",
    );
    assert_eq!(new_col.detail, "TEXT NOT NULL");
    assert_eq!(new_col.line, 6);
}

#[test]
fn sql_alter_rename_column_without_column_keyword() {
    let src = r##"
CREATE TABLE products (id INT, old_name TEXT);
ALTER TABLE products RENAME old_name TO new_name;
"##;
    let nodes = extract_file("migrations/007_rename_bare.sql", src);
    assert_eq!(
        node_named(&nodes, NodeKind::Column, "products.old_name", "dropped").line,
        3
    );
    let new_col = node_named(&nodes, NodeKind::Column, "products.new_name", "present");
    assert_eq!(new_col.detail, "TEXT");
    assert_eq!(new_col.line, 3);
}

#[test]
fn sql_alter_rename_table_replays_columns() {
    let src = r##"
CREATE TABLE accounts (
  id INTEGER PRIMARY KEY,
  email TEXT NOT NULL
);
ALTER TABLE accounts RENAME TO users;
"##;
    let nodes = extract_file("migrations/008_rename_table.sql", src);
    assert_eq!(
        node_named(&nodes, NodeKind::Column, "accounts.id", "dropped").line,
        6
    );
    assert_eq!(
        node_named(&nodes, NodeKind::Column, "accounts.email", "dropped").line,
        6
    );
    let id = node_named(&nodes, NodeKind::Column, "users.id", "present");
    assert_eq!(id.detail, "INTEGER PRIMARY KEY");
    let email = node_named(&nodes, NodeKind::Column, "users.email", "present");
    assert_eq!(email.detail, "TEXT NOT NULL");
    assert_eq!(email.line, 6);
}

#[test]
fn sql_alter_rename_unknown_table_emits_table_markers() {
    let src = r##"
ALTER TABLE legacy_accounts RENAME TO accounts;
ALTER TABLE a RENAME TO b; -- seam-ignore
"##;
    let nodes = extract_file("migrations/009_rename_unknown.sql", src);
    let old_marker = node_named(&nodes, NodeKind::Column, "legacy_accounts", "dropped");
    assert_eq!(old_marker.detail, "table");
    assert_eq!(old_marker.line, 2);
    let new_marker = node_named(&nodes, NodeKind::Column, "accounts", "present");
    assert_eq!(new_marker.detail, "table");
    assert_absent(&nodes, "a");
    assert_absent(&nodes, "b");
}

#[test]
fn sql_alter_column_type_variants_and_not_null_preservation() {
    let src = r##"
CREATE TABLE invoices (
  id INTEGER PRIMARY KEY,
  amount NUMERIC(10,2) NOT NULL,
  note TEXT NOT NULL,
  label VARCHAR(10)
);
ALTER TABLE invoices ALTER COLUMN amount TYPE VARCHAR(64) USING amount::text;
ALTER TABLE invoices ALTER COLUMN note TYPE TEXT;
ALTER TABLE invoices ALTER COLUMN label SET DATA TYPE CHAR(8);
"##;
    let nodes = extract_file("migrations/010_alter_type.sql", src);
    let amount_present: Vec<&str> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::Column && n.name == "invoices.amount" && n.shape == "present"
        })
        .map(|n| n.detail.as_str())
        .collect();
    assert_eq!(
        amount_present,
        vec!["NUMERIC(10,2) NOT NULL", "VARCHAR(64) NOT NULL"]
    );
    let note_present: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.name == "invoices.note" && n.shape == "present")
        .map(|n| n.detail.as_str())
        .collect();
    assert_eq!(note_present, vec!["TEXT NOT NULL", "TEXT NOT NULL"]);
    let label = node_named(&nodes, NodeKind::Column, "invoices.label", "present");
    // Last present node for label is the SET DATA TYPE result (nullable column).
    let label_all: Vec<&str> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::Column && n.name == "invoices.label" && n.shape == "present"
        })
        .map(|n| n.detail.as_str())
        .collect();
    assert_eq!(label.detail, "VARCHAR(10)");
    assert_eq!(label_all, vec!["VARCHAR(10)", "CHAR(8)"]);
}

#[test]
fn sql_alter_column_set_and_drop_not_null() {
    let src = r##"
CREATE TABLE t (a TEXT, b TEXT NOT NULL);
ALTER TABLE t ALTER COLUMN a SET NOT NULL;
ALTER TABLE t ALTER COLUMN a SET NOT NULL;
ALTER TABLE t ALTER COLUMN b DROP NOT NULL;
"##;
    let nodes = extract_file("migrations/011_nullability.sql", src);
    let a_details: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.name == "t.a" && n.shape == "present")
        .map(|n| n.detail.as_str())
        .collect();
    assert_eq!(a_details, vec!["TEXT", "TEXT NOT NULL", "TEXT NOT NULL"]);
    let b_details: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.name == "t.b" && n.shape == "present")
        .map(|n| n.detail.as_str())
        .collect();
    assert_eq!(b_details, vec!["TEXT NOT NULL", "TEXT"]);
    let last_b = nodes
        .iter()
        .rfind(|n| n.kind == NodeKind::Column && n.name == "t.b" && n.shape == "present")
        .unwrap();
    assert_eq!(last_b.line, 5);
}

#[test]
fn sql_alter_table_multiple_actions_in_one_statement() {
    let src = r##"
CREATE TABLE orders (id INT PRIMARY KEY, legacy TEXT);
ALTER TABLE orders
  ADD COLUMN total NUMERIC(10,2) NOT NULL,
  ADD COLUMN currency CHAR(3) NOT NULL DEFAULT 'USD',
  DROP COLUMN legacy,
  ADD CONSTRAINT chk_total CHECK (total >= 0);
"##;
    let nodes = extract_file("migrations/012_multi.sql", src);
    assert_eq!(
        column_node(&nodes, "orders.total").detail,
        "NUMERIC(10,2) NOT NULL"
    );
    assert_eq!(
        column_node(&nodes, "orders.currency").detail,
        "CHAR(3) NOT NULL DEFAULT 'USD'"
    );
    let legacy_present: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.name == "orders.legacy")
        .collect();
    assert!(legacy_present.iter().any(|n| n.shape == "present"));
    assert!(legacy_present.iter().any(|n| n.shape == "dropped"));
    assert_absent(&nodes, "orders.constraint");
}

#[test]
fn sql_drop_table_multiple_and_table_marker() {
    let src = r##"
CREATE TABLE a (x INT, y TEXT);
CREATE TABLE b (z INT);
DROP TABLE IF EXISTS a, b CASCADE;
DROP TABLE IF EXISTS ghost;
"##;
    let nodes = extract_file("migrations/013_drop_tables.sql", src);
    for col in ["a.x", "a.y", "b.z"] {
        let dropped = node_named(&nodes, NodeKind::Column, col, "dropped");
        assert_eq!(dropped.line, 4);
    }
    let ghost = node_named(&nodes, NodeKind::Column, "ghost", "dropped");
    assert_eq!(ghost.detail, "table");
    assert_eq!(ghost.line, 5);
}

#[test]
fn sql_drop_table_seam_ignore_suppresses_emission() {
    let src = r##"
CREATE TABLE c (x INT);
DROP TABLE c; -- seam-ignore
DROP TABLE IF EXISTS d; -- seam-ignore
"##;
    let nodes = extract_file("migrations/014_drop_ignore.sql", src);
    assert_eq!(column_node(&nodes, "c.x").shape, "present");
    assert!(!nodes
        .iter()
        .any(|n| n.name == "c.x" && n.shape == "dropped"));
    assert_absent(&nodes, "d");
}

#[test]
fn sql_create_table_inline_comments_and_fake_columns() {
    let src = r##"
CREATE TABLE users (
  id INTEGER PRIMARY KEY, -- primary identifier
  /* inline block */ email TEXT NOT NULL, -- contact
  -- fake_column SHOULD_NOT_APPEAR TEXT,
  name TEXT /* trailing comment */ NOT NULL
);
"##;
    let nodes = extract_file("migrations/015_comments.sql", src);
    let cols: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .collect();
    assert_eq!(cols.len(), 3, "cols: {cols:?}");
    let id = column_node(&nodes, "users.id");
    assert_eq!(id.detail, "INTEGER PRIMARY KEY");
    assert_eq!(id.line, 3);
    let email = column_node(&nodes, "users.email");
    assert_eq!(email.detail, "TEXT NOT NULL");
    assert_eq!(email.line, 4);
    let name = column_node(&nodes, "users.name");
    assert_eq!(name.detail, "TEXT NOT NULL");
    assert_eq!(name.line, 6);
    assert_absent(&nodes, "users.fake_column");
}

#[test]
fn sql_create_table_composite_keys_and_constraints_skipped() {
    let src = r##"
CREATE TABLE memberships (
  user_id INTEGER NOT NULL,
  org_id INTEGER NOT NULL,
  role VARCHAR(32) NOT NULL,
  email TEXT,
  PRIMARY KEY (user_id, org_id),
  FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
  CONSTRAINT role_check CHECK (role IN ('admin', 'member')),
  UNIQUE (email),
  KEY idx_role (role)
);
"##;
    let nodes = extract_file("migrations/016_constraints.sql", src);
    let cols: Vec<(&str, &str)> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .map(|n| (n.name.as_str(), n.detail.as_str()))
        .collect();
    assert_eq!(
        cols,
        vec![
            ("memberships.user_id", "INTEGER NOT NULL"),
            ("memberships.org_id", "INTEGER NOT NULL"),
            ("memberships.role", "VARCHAR(32) NOT NULL"),
            ("memberships.email", "TEXT"),
        ]
    );
}

#[test]
fn sql_create_table_quoted_identifiers_and_schemas() {
    let src = r##"
CREATE TABLE IF NOT EXISTS "public"."Users" (
  "UserId" INTEGER PRIMARY KEY,
  "EmailAddress" TEXT NOT NULL
);
CREATE TABLE `shop`.`orders` (
  `OrderId` BIGINT NOT NULL,
  `Total` DECIMAL(12, 2) NOT NULL
);
CREATE TABLE [analytics].[events] (
  [EventId] BIGINT NOT NULL,
  [Kind] TEXT
);
"##;
    let nodes = extract_file("migrations/017_quoted.sql", src);
    assert_eq!(
        column_node(&nodes, "users.userid").detail,
        "INTEGER PRIMARY KEY"
    );
    assert_eq!(
        column_node(&nodes, "users.emailaddress").detail,
        "TEXT NOT NULL"
    );
    assert_eq!(
        column_node(&nodes, "orders.orderid").detail,
        "BIGINT NOT NULL"
    );
    assert_eq!(
        column_node(&nodes, "orders.total").detail,
        "DECIMAL(12, 2) NOT NULL"
    );
    assert_eq!(
        column_node(&nodes, "events.eventid").detail,
        "BIGINT NOT NULL"
    );
    assert_eq!(column_node(&nodes, "events.kind").detail, "TEXT");
}

#[test]
fn sql_create_table_multiline_types_canonical_mapping() {
    use seam_core::ir::CanonicalType;
    let src = r##"
CREATE TABLE metrics (
  id BIGSERIAL PRIMARY KEY,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  ratio DOUBLE PRECISION,
  payload JSONB,
  tags TEXT[] NOT NULL,
  active BOOLEAN NOT NULL DEFAULT true,
  amount NUMERIC(10, 2) NOT NULL
);
"##;
    let nodes = extract_file("migrations/018_types.sql", src);
    let created = column_node(&nodes, "metrics.created_at");
    assert_eq!(created.detail, "TIMESTAMP WITH TIME ZONE NOT NULL");
    assert_eq!(
        CanonicalType::from_sql(&created.detail),
        CanonicalType::String
    );
    let ratio = column_node(&nodes, "metrics.ratio");
    assert_eq!(ratio.detail, "DOUBLE PRECISION");
    assert_eq!(
        CanonicalType::from_sql(&ratio.detail),
        CanonicalType::Number
    );
    let payload = column_node(&nodes, "metrics.payload");
    assert_eq!(payload.detail, "JSONB");
    assert_eq!(
        CanonicalType::from_sql(&payload.detail),
        CanonicalType::Object
    );
    let tags = column_node(&nodes, "metrics.tags");
    assert_eq!(tags.detail, "TEXT[] NOT NULL");
    assert_eq!(CanonicalType::from_sql(&tags.detail), CanonicalType::Array);
    let active = column_node(&nodes, "metrics.active");
    assert_eq!(active.detail, "BOOLEAN NOT NULL DEFAULT true");
    assert_eq!(
        CanonicalType::from_sql(&active.detail),
        CanonicalType::Boolean
    );
    let amount = column_node(&nodes, "metrics.amount");
    assert_eq!(amount.detail, "NUMERIC(10, 2) NOT NULL");
    assert_eq!(
        CanonicalType::from_sql(&amount.detail),
        CanonicalType::Number
    );
}

#[test]
fn sql_create_table_seam_ignore_standalone_inline_multiline() {
    let src = r##"
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  -- seam-ignore
  password_hash TEXT,
  secret TEXT, -- seam-ignore
  /* seam-ignore */
  salt TEXT,
  audit JSONB -- seam-ignore
    DEFAULT '{}'::jsonb,
  email TEXT NOT NULL
);
"##;
    let nodes = extract_file("migrations/019_ignore.sql", src);
    assert_eq!(column_node(&nodes, "users.id").line, 3);
    let email = column_node(&nodes, "users.email");
    assert_eq!(email.line, 11);
    assert_absent(&nodes, "users.password_hash");
    assert_absent(&nodes, "users.secret");
    assert_absent(&nodes, "users.salt");
    assert_absent(&nodes, "users.audit");
}

#[test]
fn sql_mysql_modify_and_change_column() {
    let src = r##"
CREATE TABLE products (id INT PRIMARY KEY, name VARCHAR(50), old_sku VARCHAR(20));
ALTER TABLE products MODIFY COLUMN name VARCHAR(255) NOT NULL;
ALTER TABLE products CHANGE COLUMN old_sku sku VARCHAR(32) NOT NULL;
"##;
    let nodes = extract_file("migrations/020_mysql.sql", src);
    let name_details: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.name == "products.name" && n.shape == "present")
        .map(|n| n.detail.as_str())
        .collect();
    assert_eq!(name_details, vec!["VARCHAR(50)", "VARCHAR(255) NOT NULL"]);
    assert_eq!(
        node_named(&nodes, NodeKind::Column, "products.old_sku", "dropped").line,
        4
    );
    let sku = node_named(&nodes, NodeKind::Column, "products.sku", "present");
    assert_eq!(sku.detail, "VARCHAR(32) NOT NULL");
    assert_eq!(sku.line, 4);
}

#[test]
fn sql_alter_table_only_and_schema_qualified() {
    let src = r##"
CREATE TABLE public.users (id INTEGER);
ALTER TABLE ONLY public.users ADD COLUMN email TEXT NOT NULL;
ALTER TABLE public.users DROP COLUMN IF EXISTS legacy;
"##;
    let nodes = extract_file("migrations/021_schema.sql", src);
    let email = column_node(&nodes, "users.email");
    assert_eq!(email.shape, "present");
    assert_eq!(email.detail, "TEXT NOT NULL");
    assert_eq!(email.line, 3);
    let legacy = node_named(&nodes, NodeKind::Column, "users.legacy", "dropped");
    assert_eq!(legacy.line, 4);
}

#[test]
fn sql_dollar_quoted_function_body_does_not_swallow_ddl() {
    let src = r##"
CREATE TABLE before_t (id INTEGER);
CREATE FUNCTION notify_change() RETURNS trigger AS $$
BEGIN
  PERFORM 1;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;
CREATE TABLE after_t (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
"##;
    let nodes = extract_file("migrations/022_dollar.sql", src);
    assert_eq!(column_node(&nodes, "before_t.id").detail, "INTEGER");
    assert_eq!(
        column_node(&nodes, "after_t.id").detail,
        "INTEGER PRIMARY KEY"
    );
    let name = column_node(&nodes, "after_t.name");
    assert_eq!(name.detail, "TEXT NOT NULL");
    assert_eq!(name.line, 11);
}

#[test]
fn sql_case_insensitive_ddl_keywords() {
    let src = r##"
create table if not exists items (
  id integer primary key,
  label text not null
);
alter table items add column if not exists price numeric(8, 2) not null;
alter table items rename column label to title;
alter table items alter column price set not null;
alter table items drop column if exists never_there;
"##;
    let nodes = extract_file("migrations/023_case.sql", src);
    assert_eq!(
        column_node(&nodes, "items.price").detail,
        "numeric(8, 2) not null"
    );
    assert_eq!(
        node_named(&nodes, NodeKind::Column, "items.title", "present").detail,
        "text not null"
    );
    assert_eq!(
        node_named(&nodes, NodeKind::Column, "items.never_there", "dropped").line,
        9
    );
    let price_details: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.name == "items.price" && n.shape == "present")
        .map(|n| n.detail.as_str())
        .collect();
    assert_eq!(
        price_details,
        vec!["numeric(8, 2) not null", "numeric(8, 2) not null"]
    );
}

#[test]
fn sql_create_table_like_and_as_select_ignored() {
    let src = r##"
CREATE TABLE users_copy (LIKE users INCLUDING ALL);
CREATE TABLE report AS SELECT id, name FROM users;
CREATE TABLE snapshot AS (SELECT id FROM users);
CREATE TABLE normal (id INTEGER);
"##;
    let nodes = extract_file("migrations/024_non_column.sql", src);
    let cols: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(cols, vec!["normal.id"]);
}

#[test]
fn sql_migration_replay_rename_add_drop_against_queries() {
    use seam_core::diff;
    use seam_core::ir::MismatchKind;

    let ddl = r##"
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  name TEXT,
  email TEXT
);
ALTER TABLE users RENAME COLUMN name TO full_name;
ALTER TABLE users ADD COLUMN IF NOT EXISTS status TEXT NOT NULL;
ALTER TABLE users DROP COLUMN IF EXISTS email;
"##;
    let mut nodes = extract_file("migrations/025_users.sql", ddl);
    let query = "SELECT id, name, email, status, full_name FROM users;\n";
    nodes.extend(extract_file("app/queries/users.sql", query));

    assert_eq!(
        node_named(&nodes, NodeKind::Column, "users.full_name", "present").detail,
        "TEXT"
    );
    assert_eq!(
        node_named(&nodes, NodeKind::Column, "users.status", "present").detail,
        "TEXT NOT NULL"
    );

    let mismatches = diff::verify(&nodes);
    let drift: Vec<&str> = mismatches
        .iter()
        .filter(|m| m.kind == MismatchKind::SchemaColumnDrift)
        .map(|m| m.message.as_str())
        .collect();
    assert_eq!(drift.len(), 2, "drift: {drift:?}, all: {mismatches:?}");
    assert!(drift.iter().any(|m| m.contains("users.name")));
    assert!(drift.iter().any(|m| m.contains("users.email")));
    assert!(!drift.iter().any(|m| m.contains("users.full_name")));
    assert!(!drift.iter().any(|m| m.contains("users.status")));
    assert!(!drift.iter().any(|m| m.contains("users.id")));
}

#[test]
fn sql_standalone_alter_type_and_drop_not_null_best_effort() {
    let src = r##"
ALTER TABLE users ALTER COLUMN email TYPE VARCHAR(320) USING email::varchar;
ALTER TABLE users ALTER COLUMN nickname DROP NOT NULL;
"##;
    let nodes = extract_file("migrations/026_standalone_alter.sql", src);
    let email = column_node(&nodes, "users.email");
    assert_eq!(email.detail, "VARCHAR(320)");
    assert_eq!(email.line, 2);
    let nickname = column_node(&nodes, "users.nickname");
    assert_eq!(nickname.detail, "");
}

#[test]
fn sql_quoted_strings_with_semicolons_and_comment_markers() {
    let src = r##"
CREATE TABLE notes (
  id INT,
  body TEXT DEFAULT 'semi; -- not a comment /* nope */'
);
INSERT INTO notes (body) VALUES ('a;b');
ALTER TABLE notes ADD COLUMN pinned BOOLEAN DEFAULT false;
"##;
    let nodes = extract_file("migrations/027_strings.sql", src);
    let body = column_node(&nodes, "notes.body");
    assert_eq!(
        body.detail,
        "TEXT DEFAULT 'semi; -- not a comment /* nope */'"
    );
    let pinned = column_node(&nodes, "notes.pinned");
    assert_eq!(pinned.shape, "present");
    assert_eq!(pinned.detail, "BOOLEAN DEFAULT false");
    assert_eq!(pinned.line, 7);
}

#[test]
fn sql_malformed_and_truncated_ddl_never_panics() {
    let samples = [
        "",
        ";",
        ";;;",
        "CREATE",
        "CREATE TABLE;",
        "CREATE TABLE t (",
        "CREATE TABLE t (id INT",
        "CREATE TABLE t (id INT,",
        "CREATE TABLE t ();",
        "CREATE TABLE IF NOT EXISTS;",
        "ALTER TABLE;",
        "ALTER TABLE t;",
        "ALTER TABLE t ADD;",
        "ALTER TABLE t ADD COLUMN;",
        "ALTER TABLE t DROP;",
        "ALTER TABLE t DROP COLUMN IF;",
        "ALTER TABLE t RENAME;",
        "ALTER TABLE t RENAME COLUMN a TO;",
        "ALTER TABLE t RENAME TO;",
        "ALTER TABLE t ALTER;",
        "ALTER TABLE t ALTER COLUMN a;",
        "ALTER TABLE t ALTER COLUMN a TYPE;",
        "ALTER TABLE t ALTER COLUMN a SET;",
        "ALTER TABLE t ALTER COLUMN a DROP;",
        "ALTER TABLE t MODIFY;",
        "ALTER TABLE t CHANGE COLUMN a;",
        "DROP TABLE;",
        "DROP TABLE IF EXISTS;",
        "CREATE TYPE;",
        "CREATE TYPE e;",
        "CREATE TYPE e AS;",
        "CREATE TYPE e AS ENUM;",
        "CREATE TYPE e AS ENUM ();",
        "CREATE TYPE e AS ENUM ('a', 1, 'b',);",
        "CREATE TABLE t (id INT); /* unterminated comment",
        "CREATE TABLE t (id INT); -- trailing comment",
        "CREATE TABLE t (id INT); $$ unterminated dollar",
        "CREATE TABLE \"tábl\" (\"côl\" TEXT);",
        "CREATE TABLE t (id INT); \u{0}",
        "ALTER TABLE t ADD COLUMN c INT;)",
    ];
    for input in samples {
        let nodes = extract_file("migrations/broken.sql", input);
        assert!(
            nodes.iter().all(|n| matches!(
                n.kind,
                NodeKind::Column | NodeKind::SqlRef | NodeKind::JsonField
            )),
            "unexpected node kinds for input: {input:?}"
        );
    }

    let deep = format!("CREATE TABLE deep ({});", "c INT, ".repeat(500));
    let nodes = extract_file("migrations/deep.sql", &deep);
    assert!(nodes.iter().any(|n| n.name == "deep.c"));
    let many_parens = format!("CREATE TABLE p (x {}{}", "(".repeat(100), ")");
    let _ = extract_file("migrations/parens.sql", &many_parens);
    let unicode = extract_file(
        "migrations/unicode.sql",
        "CREATE TABLE \"tábl\" (\"côl\" TEXT);",
    );
    assert!(unicode
        .iter()
        .any(|n| n.kind == NodeKind::Column && n.name == "tábl.côl"));
}

// ---------------------------------------------------------------------------
// Phase 9: examples/polyglot-commerce end-to-end fixture
// ---------------------------------------------------------------------------

#[test]
fn polyglot_commerce_example_end_to_end_drift_verification() {
    use seam_core::diff;
    use seam_core::ir::MismatchKind;

    let proto_nodes = extract_file(
        "proto/orders.proto",
        include_str!("../../../examples/polyglot-commerce/proto/orders.proto"),
    );
    let migration1_nodes = extract_file(
        "db/migrations/001_orders.sql",
        include_str!("../../../examples/polyglot-commerce/db/migrations/001_orders.sql"),
    );
    let migration2_nodes = extract_file(
        "db/migrations/002_add_currency.sql",
        include_str!("../../../examples/polyglot-commerce/db/migrations/002_add_currency.sql"),
    );
    let rust_nodes = extract_file(
        "rust-service/src/models.rs",
        include_str!("../../../examples/polyglot-commerce/rust-service/src/models.rs"),
    );
    let py_nodes = extract_file(
        "python-worker/models.py",
        include_str!("../../../examples/polyglot-commerce/python-worker/models.py"),
    );
    let go_nodes = extract_file(
        "go-gateway/types.go",
        include_str!("../../../examples/polyglot-commerce/go-gateway/types.go"),
    );
    let ts_nodes = extract_file(
        "frontend/src/schemas.ts",
        include_str!("../../../examples/polyglot-commerce/frontend/src/schemas.ts"),
    );
    let env_nodes = extract_file(
        ".env.example",
        include_str!("../../../examples/polyglot-commerce/.env.example"),
    );

    // --- Matching entities across the polyglot stack -----------------------
    // Protobuf contract
    assert_eq!(proto_field(&proto_nodes, "Order").shape, "message");
    assert_eq!(proto_field(&proto_nodes, "Order.id").detail, "string");
    assert_eq!(
        proto_field(&proto_nodes, "Order.total_amount").detail,
        "number"
    );
    assert_eq!(
        proto_field(&proto_nodes, "Order.coupon_code").detail,
        "string | null"
    );
    assert_eq!(
        proto_field(&proto_nodes, "Order.total_cents").detail,
        "number"
    );
    assert_eq!(proto_field(&proto_nodes, "Order.currency").detail, "string");
    assert_eq!(
        proto_field(&proto_nodes, "Order.items").detail,
        "OrderItem[]"
    );
    assert_eq!(
        proto_field(&proto_nodes, "OrderItem.unit_price_cents").detail,
        "number"
    );

    // SQL migrations (Phase 8 DDL features)
    let mut sql_nodes = migration1_nodes.clone();
    sql_nodes.extend(migration2_nodes.iter().cloned());
    let status_enum = sql_enum_node(&sql_nodes, "order_status", "enum");
    assert_eq!(status_enum.detail, "pending|paid|shipped|cancelled");
    assert_eq!(
        sql_enum_node(&sql_nodes, "order_status.pending", "order_status").detail,
        "enum_value"
    );
    for (col, detail) in [
        ("orders.id", "UUID PRIMARY KEY"),
        ("orders.customer_email", "TEXT NOT NULL"),
        ("orders.status", "order_status NOT NULL DEFAULT 'pending'"),
        ("orders.total_amount", "BIGINT NOT NULL"),
        ("orders.coupon_code", "TEXT"),
        ("orders.total_cents", "BIGINT NOT NULL"),
        ("orders.currency", "CHAR(3) NOT NULL DEFAULT 'USD'"),
        (
            "order_items.order_id",
            "UUID NOT NULL REFERENCES orders(id) ON DELETE CASCADE",
        ),
        ("order_items.sku", "TEXT NOT NULL"),
        ("order_items.quantity", "INTEGER NOT NULL"),
        ("order_items.unit_price_cents", "BIGINT NOT NULL"),
    ] {
        let node = column_node(&sql_nodes, col);
        assert_eq!(node.shape, "present", "{col}");
        assert_eq!(node.detail, detail, "{col}");
    }
    let item_columns = sql_nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.name.starts_with("order_items."))
        .count();
    assert_eq!(
        item_columns, 5,
        "composite UNIQUE constraint must not emit columns: {sql_nodes:?}"
    );
    assert!(!sql_nodes
        .iter()
        .any(|n| n.kind == NodeKind::Column && n.name.to_lowercase().contains("unique")));

    // Rust service
    assert_eq!(rust_field(&rust_nodes, "Order.id").detail, "String");
    assert_eq!(rust_field(&rust_nodes, "Order.total_amount").detail, "i64");
    assert_eq!(
        rust_field(&rust_nodes, "Order.coupon_code").detail,
        "Option<String>"
    );
    assert_eq!(rust_field(&rust_nodes, "Order.total_cents").detail, "i64");
    assert_eq!(
        rust_field(&rust_nodes, "Order.items").detail,
        "Vec<OrderItem>"
    );
    assert_eq!(rust_field(&rust_nodes, "OrderItem.quantity").detail, "i32");
    assert!(rust_nodes
        .iter()
        .any(|n| n.kind == NodeKind::EnvRead && n.name == "DATABASE_URL"));

    // Python worker
    let py_field = |name: &str| {
        py_nodes
            .iter()
            .find(|n| n.kind == NodeKind::JsonField && n.name == name)
            .unwrap_or_else(|| panic!("missing Python field {name}: {py_nodes:?}"))
    };
    assert_eq!(py_field("Order.id").detail, "str");
    assert_eq!(py_field("Order.total_amount").detail, "int");
    assert_eq!(py_field("Order.coupon_code").detail, "Optional[str]");
    assert_eq!(py_field("Order.total_cents").detail, "int");
    assert_eq!(py_field("Order.items").detail, "list[OrderItem]");
    assert_eq!(py_field("OrderItem.unit_price_cents").detail, "int");
    assert!(py_nodes
        .iter()
        .any(|n| n.kind == NodeKind::EnvRead && n.name == "REDIS_URL"));

    // Go gateway
    assert_eq!(go_field(&go_nodes, "Order.id").detail, "string");
    assert_eq!(go_field(&go_nodes, "Order.total_amount").detail, "int64");
    assert_eq!(go_field(&go_nodes, "Order.coupon_code").detail, "*string");
    assert_eq!(go_field(&go_nodes, "Order.total_cents").detail, "int64");
    assert_eq!(go_field(&go_nodes, "Order.items").detail, "[]OrderItem");
    assert_eq!(
        go_field(&go_nodes, "OrderItem.unit_price_cents").detail,
        "int64"
    );
    for key in ["ORDER_QUEUE", "PORT"] {
        assert!(
            go_nodes
                .iter()
                .any(|n| n.kind == NodeKind::EnvRead && n.name == key),
            "missing Go env read {key}"
        );
    }

    // Frontend Zod schemas
    assert_eq!(runtime_field(&ts_nodes, "Order").shape, "zod");
    assert_eq!(runtime_field(&ts_nodes, "OrderItem").shape, "zod");
    assert_eq!(runtime_field(&ts_nodes, "Order.id").detail, "string");
    assert_eq!(
        runtime_field(&ts_nodes, "Order.customer_email").detail,
        "string"
    );
    assert_eq!(runtime_field(&ts_nodes, "Order.total").detail, "number");
    assert_eq!(
        runtime_field(&ts_nodes, "Order.coupon_code").detail,
        "string"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "Order.total_cents").detail,
        "string"
    );
    assert_eq!(runtime_field(&ts_nodes, "Order.currency").detail, "string");
    assert_eq!(runtime_field(&ts_nodes, "Order.items").detail, "unknown[]");
    assert_eq!(
        runtime_field(&ts_nodes, "OrderItem.unit_price_cents").detail,
        "number"
    );

    // Environment contract
    let env_keys: Vec<&str> = env_nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvKey)
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(
        env_keys,
        vec!["DATABASE_URL", "REDIS_URL", "ORDER_QUEUE", "PORT"]
    );

    // Deliberate drift #2 (nullability mismatch): preserved in raw details
    // across proto/Go/Rust/Python vs the non-nullable frontend schema. The
    // canonical diff compares base types only, so this drift is verified at
    // the IR-detail level.
    assert_eq!(go_field(&go_nodes, "Order.coupon_code").detail, "*string");
    assert!(rust_field(&rust_nodes, "Order.coupon_code")
        .detail
        .starts_with("Option<"));
    assert!(py_field("Order.coupon_code")
        .detail
        .starts_with("Optional["));
    assert_eq!(
        proto_field(&proto_nodes, "Order.coupon_code").detail,
        "string | null"
    );
    assert_eq!(
        runtime_field(&ts_nodes, "Order.coupon_code").detail,
        "string"
    );
    assert_eq!(column_node(&sql_nodes, "orders.coupon_code").detail, "TEXT");
    assert!(!column_node(&sql_nodes, "orders.coupon_code")
        .detail
        .to_uppercase()
        .contains("NOT NULL"));

    // --- Machine-verifiable drifts -----------------------------------------
    let mut nodes = Vec::new();
    for set in [
        &proto_nodes,
        &migration1_nodes,
        &migration2_nodes,
        &rust_nodes,
        &py_nodes,
        &go_nodes,
        &ts_nodes,
        &env_nodes,
    ] {
        nodes.extend(set.iter().cloned());
    }

    let mismatches = diff::verify(&nodes);
    assert_eq!(
        mismatches.len(),
        4,
        "expected exactly the recorded cross-boundary mismatches: {mismatches:#?}"
    );

    // Deliberate drift #1 (renamed field): frontend still expects `total`
    // while the contract/backends renamed it to `total_amount`.
    let field_removed: Vec<_> = mismatches
        .iter()
        .filter(|m| m.kind == MismatchKind::FieldRemoved)
        .collect();
    assert_eq!(field_removed.len(), 1, "mismatches: {mismatches:#?}");
    assert_eq!(field_removed[0].severity, Severity::Error);
    assert!(
        field_removed[0].message.contains("Order.total"),
        "unexpected message: {}",
        field_removed[0].message
    );
    assert_eq!(
        field_removed[0].consumer.as_ref().map(|r| r.file.as_str()),
        Some("frontend/src/schemas.ts")
    );
    let rust_order = rust_nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == "Order.total_amount")
        .unwrap();
    assert_eq!(rust_order.shape, "Order");
    assert!(proto_nodes.iter().any(|n| n.name == "Order.total_amount"));
    assert!(sql_nodes
        .iter()
        .any(|n| n.kind == NodeKind::Column && n.name == "orders.total_amount"));

    // Deliberate drift #3 (missing env var): STRIPE_API_KEY is read by the Rust
    // service but absent from .env.example.
    let missing_env: Vec<_> = mismatches
        .iter()
        .filter(|m| m.kind == MismatchKind::MissingEnvKey)
        .collect();
    assert_eq!(missing_env.len(), 1, "mismatches: {mismatches:#?}");
    assert_eq!(missing_env[0].severity, Severity::Error);
    assert!(
        missing_env[0].message.contains("STRIPE_API_KEY"),
        "unexpected message: {}",
        missing_env[0].message
    );

    // Deliberate drift #4 (type mismatch): total_cents is integer cents across
    // the backends/DB/proto, but the frontend schema types it as a string.
    // Deliberate drift #2 (nullability mismatch) is also surfaced as a
    // TypeMismatch warning for coupon_code (`*string` vs `string`).
    let type_drift: Vec<_> = mismatches
        .iter()
        .filter(|m| m.kind == MismatchKind::TypeMismatch)
        .collect();
    assert_eq!(type_drift.len(), 2, "mismatches: {mismatches:#?}");
    assert!(type_drift.iter().all(|m| m.severity == Severity::Warning));
    let total_cents = type_drift
        .iter()
        .find(|m| m.message.contains("Order.total_cents"))
        .expect("total_cents type drift missing");
    assert!(
        total_cents.message.contains("int64") && total_cents.message.contains("string"),
        "unexpected message: {}",
        total_cents.message
    );
    let coupon_code = type_drift
        .iter()
        .find(|m| m.message.contains("Order.coupon_code"))
        .expect("coupon_code nullability drift missing");
    assert!(
        coupon_code.message.contains("nullability"),
        "unexpected message: {}",
        coupon_code.message
    );

    // Everything else lines up: no column drift, no missing endpoints, no
    // orphan env keys.
    for kind in [
        MismatchKind::SchemaColumnDrift,
        MismatchKind::MissingEndpoint,
        MismatchKind::OrphanEnvVar,
    ] {
        assert!(
            !mismatches.iter().any(|m| m.kind == kind),
            "unexpected {kind:?}: {mismatches:#?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Phase 10: adversarial & fuzz robustness tests
// ---------------------------------------------------------------------------

const FUZZ_ALPHABET: &str = "abcXYZ019_{}[]()<>=:;,.\"'`/\\|&$#@!?+-*% \n\té😀\u{0}";

fn fuzz_text(seed: u64, len: usize) -> String {
    let chars: Vec<char> = FUZZ_ALPHABET.chars().collect();
    let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut out = String::with_capacity(len * 2);
    for _ in 0..len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let idx = ((state >> 33) as usize) % chars.len();
        out.push(chars[idx]);
    }
    out
}

fn assert_safe_nodes(nodes: &[seam_core::ir::ContractNode], expected_file: &str) {
    use seam_core::ir::{MAX_DETAIL_BYTES, MAX_NAME_BYTES, MAX_SHAPE_BYTES};
    for node in nodes {
        assert_eq!(node.file, expected_file, "node file mismatch: {node:?}");
        assert!(node.line >= 1, "line numbers are 1-based: {node:?}");
        assert!(
            node.name.len() <= MAX_NAME_BYTES,
            "node name exceeds cap: {} bytes",
            node.name.len()
        );
        assert!(
            node.shape.len() <= MAX_SHAPE_BYTES,
            "node shape exceeds cap: {} bytes",
            node.shape.len()
        );
        assert!(
            node.detail.len() <= MAX_DETAIL_BYTES,
            "node detail exceeds cap: {} bytes",
            node.detail.len()
        );
        for (label, text) in [
            ("name", node.name.as_str()),
            ("shape", node.shape.as_str()),
            ("detail", node.detail.as_str()),
        ] {
            assert!(
                !text
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t'),
                "control byte survived sanitization in {label}: {text:?}"
            );
        }
    }
}

// ----- TypeScript / JavaScript ---------------------------------------------

#[test]
fn adversarial_ts_unclosed_and_garbage_constructs_never_panic() {
    let inputs: Vec<String> = [
        "export interface Order { id: number; total: number",
        "export interface X {\n  a: string\n",
        "const s = \"unterminated",
        "const s = 'unterminated \\",
        "const t = `hello ${",
        "/* unterminated comment",
        "export const UserSchema = z.object({",
        "export const UserSchema = z.object({ id: z.string().optional(",
        "function f() { fetch(\"/api/orders/",
        "async function f(){ await axios.get(`/api/${",
        "process.env.",
        "const x = pgTable(\"users\", {",
        "interface Database {\n  users: {\n    id: number;\n",
        "const x = v.object({ id: v.pipe(v.string(), v.optional(",
        "}}}}]]]))))>",
        "const x = z.object({ a: z.literal(\"\\é😀\") });",
        "export const S = z.object({ id: z.string() }).pick({",
        "export const S = z.object({ id: z.string() }).extend(S).",
        "export const S = z.object({ id: z.string() }).merge(",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    for input in &inputs {
        let nodes = extract_file("web/broken.ts", input);
        assert_safe_nodes(&nodes, "web/broken.ts");
    }
    // `.js` and `.tsx` share the same extractor and must be equally robust.
    for input in &inputs {
        let js_nodes = extract_file("web/broken.js", input);
        assert_safe_nodes(&js_nodes, "web/broken.js");
        let tsx_nodes = extract_file("web/broken.tsx", input);
        assert_safe_nodes(&tsx_nodes, "web/broken.tsx");
    }
}

#[test]
fn adversarial_ts_escaped_multibyte_and_comments_are_safe() {
    let src = r##"
export const OrderSchema = z.object({
  id: z.string(),
  // é😀 comment
  label: z.literal("\\é😀"),
  /* nested quote " */
  total: z.number().optional(),
});
const loose = `unterminated ${"\\é"}
"##;
    let nodes = extract_file("web/escaped.ts", src);
    assert_safe_nodes(&nodes, "web/escaped.ts");
    assert_eq!(runtime_field(&nodes, "OrderSchema.id").detail, "string");
    assert_eq!(runtime_field(&nodes, "OrderSchema.label").detail, "string");
    assert_eq!(
        runtime_field(&nodes, "OrderSchema.total").detail,
        "number | null"
    );
}

#[test]
fn adversarial_ts_deeply_nested_generics_and_zod_chains() {
    let mut deep_type = String::from("string");
    for _ in 0..120 {
        deep_type = format!("Array<{deep_type}>");
    }
    let ts_src = format!("export interface Deep {{\n  nested: {deep_type};\n}}\n");
    let ts_nodes = extract_file("web/deep.ts", &ts_src);
    assert_safe_nodes(&ts_nodes, "web/deep.ts");
    let nested = ts_nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == "Deep.nested");
    assert!(
        nested.is_some(),
        "deep interface field should parse: {ts_nodes:?}"
    );
    assert!(nested.unwrap().detail.starts_with("Array<"));

    let chain = ".optional()".repeat(200);
    let zod_src =
        format!("export const DeepSchema = z.object({{\n  id: z.string(){chain},\n}});\n");
    let zod_nodes = extract_file("web/deep-schema.ts", &zod_src);
    assert_safe_nodes(&zod_nodes, "web/deep-schema.ts");
    assert_eq!(
        runtime_field(&zod_nodes, "DeepSchema.id").detail,
        "string | null"
    );
}

#[test]
fn adversarial_ts_zod_valibot_operations_on_malformed_objects_terminate() {
    let malformed = [
        "export const S = z.object({ id: z.string() }).pick(",
        "export const S = z.object({ id: z.string() }).pick({ id: true",
        "export const S = z.object({ id: z.string() }).omit([\"id\"",
        "export const S = z.object({ id: z.string() }).extend({",
        "export const S = z.object({ id: z.string() }).merge(Unknown).extend({",
        "export const S = v.object({ id: v.pipe(v.string(), v.optional(",
        "export const S = v.object({ id: v.picklist([\"a\", \"b\") });",
        "export const S = v.partial(v.object({ id: v.string() }",
        "export const S = z.object({ a: z.string() }).array().optional().nullable().nullish().default(",
    ];
    for input in malformed {
        let nodes = extract_file("web/chain-broken.ts", input);
        assert_safe_nodes(&nodes, "web/chain-broken.ts");
    }

    let valid = r##"
export const S = z.object({ id: z.string(), name: z.number() })
  .omit({ id: true })
  .partial()
  .extend({ email: z.string().email() });
"##;
    let nodes = extract_file("web/chain.ts", valid);
    assert_safe_nodes(&nodes, "web/chain.ts");
    assert_absent(&nodes, "S.id");
    assert_eq!(runtime_field(&nodes, "S.name").detail, "number | null");
    assert_eq!(runtime_field(&nodes, "S.email").detail, "string");
}

#[test]
fn fuzz_ts_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!(
            "export interface F {{ f: string; }}\n{}\nconst S = z.object({{ id: {} }});",
            fuzz_text(seed, 220),
            fuzz_text(seed * 7919, 40)
        );
        let nodes = extract_file("web/fuzz.ts", &input);
        assert_safe_nodes(&nodes, "web/fuzz.ts");
    }
}

// ----- Rust -----------------------------------------------------------------

#[test]
fn adversarial_rust_truncated_structs_attributes_and_routes() {
    let inputs = [
        "#[derive(Serialize)]\npub struct Order {\n    pub id: u64,\n    #[serde(rename = \"unterminated\n    pub total: f64,\n",
        "#[derive(Serialize)]\npub struct Broken { pub a: String,",
        "#[derive(Serialize)]\npub struct Garbage<'a> { pub x: &'a str // unclosed",
        "#[get(\"/api/orders/{id}\")]\nasync fn get_order(",
        "pub fn q() { let _ = std::env::var(\"UNCLOSED",
        "pub fn q() { let _ = \"SELECT id FROM users WHERE name = '\"; }",
        "/* unterminated comment",
        "const S: &str = \"\\",
        "#[serde(rename = \"\\é😀\")]\npub struct X { pub a: String }",
    ];
    for input in inputs {
        let nodes = extract_file("src/broken.rs", input);
        assert_safe_nodes(&nodes, "src/broken.rs");
    }
}

#[test]
fn adversarial_rust_diesel_and_seaorm_malformed_macros() {
    let inputs = [
        "table! { users (id) { id -> Integer, name -> Text, } }",
        "table! { users (id) { id -> Nullable<Text, }}}",
        "table! {",
        "table! { users (id) { id -> Integer } } table! { posts (id) { id -> Integer, ",
        "#[derive(DeriveEntityModel)]\n#[sea_orm(table_name = \"users\")]\npub struct Model {\n    #[sea_orm(primary_key)]\n    pub id: i32,\n    #[sea_orm(column_type = \"Text",
        "#[derive(Serialize)]\n#[serde(rename_all = \"not_a_case\")]\npub struct Odd { pub id: String }",
        "table! { users (id) { id -> Integer, \"unterminated } }",
        "sea_orm::entity! { Model { id: i32, }",
    ];
    for input in inputs {
        let nodes = extract_file("src/broken_macro.rs", input);
        assert_safe_nodes(&nodes, "src/broken_macro.rs");
    }
}

#[test]
fn adversarial_rust_deep_generics_and_long_tokens() {
    let deep = format!(
        "pub struct Deep {{ pub f: Option<{}String{} }}",
        "Vec<".repeat(300),
        ">".repeat(300)
    );
    let nodes = extract_file("src/deep.rs", &deep);
    assert_safe_nodes(&nodes, "src/deep.rs");

    let long_ident = format!(
        "pub struct Long {{\n    pub {}: String,\n}}",
        "a".repeat(5000)
    );
    let nodes = extract_file("src/long.rs", &long_ident);
    assert_safe_nodes(&nodes, "src/long.rs");
    assert!(nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && n.name.starts_with("Long."))
        .all(|n| n.name.len() <= seam_core::ir::MAX_NAME_BYTES));

    let raw = "pub const X: &str = r#\"unterminated raw string with \"quotes\" and é😀";
    let nodes = extract_file("src/raw.rs", raw);
    assert_safe_nodes(&nodes, "src/raw.rs");
}

#[test]
fn fuzz_rust_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!(
            "#[derive(Serialize)]\npub struct F {{ pub id: String }}\n{}\n",
            fuzz_text(seed, 260)
        );
        let nodes = extract_file("src/fuzz.rs", &input);
        assert_safe_nodes(&nodes, "src/fuzz.rs");
    }
}

// ----- Python ---------------------------------------------------------------

#[test]
fn adversarial_python_malformed_classes_decorators_and_calls() {
    let inputs = [
        "class Order(BaseModel):\n    id: int\n    bad: Optional[",
        "class Broken(BaseModel):\n\tdef weird(",
        "@dataclass\nclass D:\n    x: str = Field(",
        "@\nclass X(\n",
        "os.getenv(\"UNCLOSED",
        "os.environ[",
        "q = \"SELECT id FROM users WHERE name = 'unterminated",
        "b'\\\\x'\n\"\"\"unclosed triple",
        "@app.get(\"/api/orders/{id}\"\nasync def get_order(",
        "from pydantic import BaseModel\nclass X(BaseModel):\n    email: str = Field(alias=\"\\é😀\"\n    id: int",
    ];
    for input in inputs {
        let nodes = extract_file("app/broken.py", input);
        assert_safe_nodes(&nodes, "app/broken.py");
    }
}

#[test]
fn adversarial_python_escaped_multibyte_strings_are_safe() {
    let src = r##"
from fastapi import FastAPI
from pydantic import BaseModel, Field

app = FastAPI()

@app.get("/api/\\é😀/{id}")
async def get_thing(id: int):
    return os.getenv("THING_URL", "\\é😀")

class Profile(BaseModel):
    name: str = "\\é😀"
    nickname: str = Field(alias="nick\\é")
"##;
    let nodes = extract_file("app/escaped.py", src);
    assert_safe_nodes(&nodes, "app/escaped.py");
    let name = nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name.ends_with(".name"))
        .expect("Profile field should be extracted");
    assert_eq!(name.detail, "str");
    assert!(nodes
        .iter()
        .any(|n| n.kind == NodeKind::EnvRead && n.name == "THING_URL"));
}

#[test]
fn adversarial_python_deep_annotations_and_unicode_fields() {
    let mut ty = String::from("str");
    for _ in 0..80 {
        ty = format!("Optional[list[{ty}]]");
    }
    let src = format!(
        "from pydantic import BaseModel\nclass Deep(BaseModel):\n    value: {ty}\n    π: int\n"
    );
    let nodes = extract_file("app/deep.py", &src);
    assert_safe_nodes(&nodes, "app/deep.py");
    if let Some(value) = nodes
        .iter()
        .find(|n| n.kind == NodeKind::JsonField && n.name == "Deep.value")
    {
        assert!(value.detail.starts_with("Optional[list["));
    }
    let long_indent = format!("class Long(BaseModel):\n{}id: int\n", " ".repeat(500));
    let nodes = extract_file("app/long_indent.py", &long_indent);
    assert_safe_nodes(&nodes, "app/long_indent.py");
}

#[test]
fn adversarial_python_malformed_routes_env_and_sql_strings() {
    let inputs = [
        "from fastapi import FastAPI\napp = FastAPI()\n@app.get(\"/api/items/{id}\", methods=[\"GET\", 123]\nasync def f(): ...",
        "os.environ.get(\"A\\é😀\",", 
        "x = 'SELECT id, name FROM users WHERE name = \"unterminated"
        ,
        "class X(BaseModel):\n    a: int = Field(default=(\n",
        "from pydantic import BaseModel\nclass X(BaseModel):\n    field_name: \n",
    ];
    for input in inputs {
        let nodes = extract_file("app/malformed.py", input);
        assert_safe_nodes(&nodes, "app/malformed.py");
    }
}

#[test]
fn fuzz_python_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!(
            "from pydantic import BaseModel\nclass F(BaseModel):\n    id: int\n{}\n",
            fuzz_text(seed, 240)
        );
        let nodes = extract_file("app/fuzz.py", &input);
        assert_safe_nodes(&nodes, "app/fuzz.py");
    }
}

// ----- Go -------------------------------------------------------------------

#[test]
fn adversarial_go_malformed_structs_and_tags() {
    let inputs = [
        "package models\ntype Order struct {\n ID string `json:\"id\"\n Name string `json:\"name`\n Bad string `json:\n}",
        "package models\ntype Unclosed struct {\n A string `json:\"a\"`",
        "package models\ntype Broken struct {\n A string `json:\"\\é😀\"`\n B string `json:\"x\" malformed`\n}",
        "package models\ntype Empty struct {\n}",
        "package main\nfunc main() { http.HandleFunc(\"/api/orders/\", handler",
        "package main\nfunc f() { r.GET(\"/api/é/😀/{id}\", h) }",
        "package main\ntype X struct {\n F func(a int) `json:\"f\"`\n}",
        "package models\n// é😀 `unterminated tag\ntype Y struct { A string `json:\"a\"` }",
    ];
    for input in inputs {
        let nodes = extract_file("models/broken.go", input);
        assert_safe_nodes(&nodes, "models/broken.go");
    }
    let valid = r##"
package models

type Good struct {
    ID string `json:"id"`
}
"##;
    let nodes = extract_file("models/good.go", valid);
    assert_eq!(go_field(&nodes, "Good.id").detail, "string");
}

#[test]
fn adversarial_go_embedded_cycles_and_deep_chains_terminate() {
    let cycles = r##"
package models

type A struct {
    B
}

type B struct {
    A
}

type Self struct {
    *Self
    Name string `json:"name"`
}
"##;
    let nodes = extract_file("models/cycles.go", cycles);
    assert_safe_nodes(&nodes, "models/cycles.go");
    assert_eq!(go_field(&nodes, "Self.name").detail, "string");

    let mut chain = String::from("package models\n\n");
    chain.push_str("type L0 struct {\n    Value string `json:\"value\"`\n}\n");
    for i in 1..=40 {
        chain.push_str(&format!("type L{i} struct {{\n    L{}\n}}\n", i - 1));
    }
    let nodes = extract_file("models/chain.go", &chain);
    assert_safe_nodes(&nodes, "models/chain.go");
}

#[test]
fn adversarial_go_malformed_routes_and_unicode_paths() {
    let inputs = [
        "package main\nfunc f() { r.POST(\n",
        "package main\nfunc f() { r.PUT(\"\" , h) }",
        "package main\nfunc f() { r.DELETE(\"\\é😀\", h) }",
        "package main\nfunc f() { http.HandleFunc(\"\", h); http.HandleFunc(\"/api/orders/{id}\" }",
        "package main\ntype X struct { `json:\"a\"` }",
    ];
    for input in inputs {
        let nodes = extract_file("svc/routes.go", input);
        assert_safe_nodes(&nodes, "svc/routes.go");
    }
}

#[test]
fn fuzz_go_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!(
            "package models\ntype F struct {{ ID string `json:\"id\"` }}\n{}\n",
            fuzz_text(seed, 240)
        );
        let nodes = extract_file("svc/fuzz.go", &input);
        assert_safe_nodes(&nodes, "svc/fuzz.go");
    }
}

// ----- SQL ------------------------------------------------------------------

#[test]
fn adversarial_sql_unterminated_lexical_constructs() {
    let inputs = [
        "CREATE TABLE t (id INT, name TEXT -- trailing",
        "CREATE TABLE t (id INT, name TEXT /* unclosed",
        "SELECT 'unterminated FROM users;",
        "CREATE FUNCTION f() RETURNS int AS $$ BEGIN RETURN 1; ",
        "ALTER TABLE users ADD COLUMN x TEXT DEFAULT 'it''s;",
        "CREATE TABLE \"weird (id INT",
        "CREATE TABLE t (id INT DEFAULT '\\\\é😀);",
        "ALTER TABLE t RENAME COLUMN \"unterminated TO x;",
        "/* /* nested */ CREATE TABLE hidden (id INT);",
    ];
    for input in inputs {
        let nodes = extract_file("migrations/broken.sql", input);
        assert_safe_nodes(&nodes, "migrations/broken.sql");
    }
}

#[test]
fn adversarial_sql_unicode_and_control_boundaries() {
    let inputs = vec![
        "CREATE TABLE \"é😀\" (\"ïd\" INT, name TEXT);".to_string(),
        "CREATE TABLE t (id INT); -- é😀 comment\nALTER TABLE t ADD COLUMN label TEXT;".to_string(),
        "CREATE TABLE t (\u{0}id INT, name TEXT);\nCREATE TABLE ok (id INT);".to_string(),
        "CREATE TABLE t (id INT DEFAULT 1);\r\nALTER TABLE t ADD COLUMN x TEXT;\r\n".to_string(),
    ];
    for input in &inputs {
        let nodes = extract_file("migrations/unicode.sql", input);
        assert_safe_nodes(&nodes, "migrations/unicode.sql");
    }
    let nodes = extract_file("migrations/unicode.sql", &inputs[2]);
    assert_eq!(column_node(&nodes, "ok.id").detail, "INT");
}

#[test]
fn adversarial_sql_deep_nesting_and_huge_ddl() {
    let mut wide = String::from("CREATE TABLE wide (\n");
    for i in 0..200 {
        wide.push_str(&format!("  c{i} INT,\n"));
    }
    wide.push_str("  last TEXT\n);\n");
    let nodes = extract_file("migrations/wide.sql", &wide);
    assert_safe_nodes(&nodes, "migrations/wide.sql");
    assert_eq!(column_node(&nodes, "wide.c0").detail, "INT");
    assert_eq!(column_node(&nodes, "wide.c199").detail, "INT");
    assert_eq!(column_node(&nodes, "wide.last").detail, "TEXT");
    assert_eq!(
        nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Column && n.name.starts_with("wide."))
            .count(),
        201
    );

    let deep_select = format!("SELECT {}1{} FROM t;\n", "(".repeat(200), ")".repeat(200));
    let nodes = extract_file("migrations/deep_select.sql", &deep_select);
    assert_safe_nodes(&nodes, "migrations/deep_select.sql");

    let deep_default = format!(
        "CREATE TABLE deep (id INT DEFAULT {}1{});\n",
        "(".repeat(200),
        ")".repeat(200)
    );
    let nodes = extract_file("migrations/deep_default.sql", &deep_default);
    assert_safe_nodes(&nodes, "migrations/deep_default.sql");
    assert_eq!(column_node(&nodes, "deep.id").shape, "present");

    let long_ident = format!("CREATE TABLE big (id INT, {} TEXT);\n", "a".repeat(4000));
    let nodes = extract_file("migrations/long_ident.sql", &long_ident);
    assert_safe_nodes(&nodes, "migrations/long_ident.sql");
    assert!(nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .all(|n| n.name.len() <= seam_core::ir::MAX_NAME_BYTES));
}

#[test]
fn adversarial_sql_alter_and_drop_chains_on_unknown_tables() {
    let src = r##"
ALTER TABLE ghost RENAME TO phantom;
ALTER TABLE ghost DROP COLUMN x;
ALTER TABLE ghost RENAME COLUMN a TO b;
ALTER TABLE ghost ADD COLUMN IF NOT EXISTS c TEXT;
ALTER TABLE ghost ALTER COLUMN d SET NOT NULL;
ALTER TABLE ghost ALTER COLUMN e DROP NOT NULL;
DROP TABLE ghost;
DROP TABLE IF EXISTS phantom CASCADE;
ALTER TABLE orders RENAME TO orders_v2;
ALTER TABLE orders_v2 ADD COLUMN code TEXT;
"##;
    let nodes = extract_file("migrations/chains.sql", src);
    assert_safe_nodes(&nodes, "migrations/chains.sql");
    for node in nodes.iter().filter(|n| n.kind == NodeKind::Column) {
        if node.name.starts_with("ghost.") {
            assert!(
                !node.shape.is_empty(),
                "ghost column must carry a shape: {node:?}"
            );
        }
    }
    assert_eq!(column_node(&nodes, "orders_v2.code").detail, "TEXT");
}

#[test]
fn fuzz_sql_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!(
            "CREATE TABLE f (id INT, name TEXT);\n{}\n",
            fuzz_text(seed, 260)
        );
        let nodes = extract_file("migrations/fuzz.sql", &input);
        assert_safe_nodes(&nodes, "migrations/fuzz.sql");
    }
}

// ----- Prisma ---------------------------------------------------------------

#[test]
fn adversarial_prisma_malformed_models_and_attributes() {
    let inputs = [
        "model Broken {",
        "model X { id @id }",
        "model Y { a String @map(\"unterminated)\n}",
        "model Z { id Int @@map(\"unterminated }\n}",
        "model Empty {}\nmodel Garbage {\n  id\n  @@index([",
        "model A { id Int @map(\"\\é😀\") }",
        "// model Fake { id Int }\nmodel Real {\n  id Int\n}",
    ];
    for input in inputs {
        let nodes = extract_file("prisma/broken.prisma", input);
        assert_safe_nodes(&nodes, "prisma/broken.prisma");
    }

    let valid_then_broken = r##"
model Good {
  id Int @id
  email String @map("email_addr")
}

model Broken {
  id
"##;
    let nodes = extract_file("prisma/good.prisma", valid_then_broken);
    assert_safe_nodes(&nodes, "prisma/good.prisma");
    assert_eq!(column_node(&nodes, "good.id").detail, "Int");
    assert_eq!(column_node(&nodes, "good.email_addr").detail, "String");
}

#[test]
fn adversarial_prisma_deep_unclosed_models_and_long_lines() {
    let mut deep = String::new();
    for i in 0..25 {
        deep.push_str(&format!("model M{i} {{\n"));
    }
    let nodes = extract_file("prisma/unclosed.prisma", &deep);
    assert_safe_nodes(&nodes, "prisma/unclosed.prisma");

    let long = format!("model L {{\n  x {}\n}}\n", "A".repeat(5000));
    let nodes = extract_file("prisma/long.prisma", &long);
    assert_safe_nodes(&nodes, "prisma/long.prisma");
    assert!(nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .all(|n| n.detail.len() <= seam_core::ir::MAX_DETAIL_BYTES));
}

#[test]
fn fuzz_prisma_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!("model F {{\n  id Int @id\n}}\n{}\n", fuzz_text(seed, 220));
        let nodes = extract_file("prisma/fuzz.prisma", &input);
        assert_safe_nodes(&nodes, "prisma/fuzz.prisma");
    }
}

// ----- Env / Compose --------------------------------------------------------

#[test]
fn adversarial_env_malformed_lines_and_secret_safety() {
    let mut src = String::from(
        r##"# comment
=missing
FOO
1BAD=x
export=not_export
export   GOOD_KEY=super-secret-value-123
export	TAB_KEY=	secret
"QUOTED_KEY"="secret"
'single' = x
UNTERMINATED="still secret
EMPTY_VALUE=
UNICODE_KEY_é=secret
GOOD2=ok
"##,
    );
    src.push_str("\0NULLKEY=secret\n");
    let nodes = extract_file(".env.example", &src);
    assert_safe_nodes(&nodes, ".env.example");
    let keys: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvKey)
        .map(|n| n.name.as_str())
        .collect();
    for expected in [
        "GOOD_KEY",
        "TAB_KEY",
        "QUOTED_KEY",
        "single",
        "UNTERMINATED",
        "EMPTY_VALUE",
        "GOOD2",
    ] {
        assert!(
            keys.contains(&expected),
            "missing env key {expected}: {keys:?}"
        );
    }
    for rejected in ["1BAD", "UNICODE_KEY_é", "NULLKEY", "=missing", "FOO"] {
        assert!(
            !keys.contains(&rejected),
            "invalid env key {rejected} leaked: {keys:?}"
        );
    }
    for node in &nodes {
        assert!(
            node.detail.is_empty(),
            "env values must never be stored: {node:?}"
        );
        assert!(node.shape.is_empty() || node.shape == "env-file");
        assert!(!node.name.contains("secret"));
        assert!(!node.shape.contains("secret"));
    }
}

#[test]
fn adversarial_env_compose_malformed_yaml_and_inline_forms() {
    let src = r##"
services:
  app:
    environment:
      API_KEY: topsecret
      - LIST_KEY=abc
      WEIRD KEY: nope
      9BAD: x
    ports:
      - "8080:80"
  other:
    environment: [A=1, B=2, 3BAD=, C]
  third:
    environment: {D: "secret", E: 1}
  fourth:
    environment: "unterminated
  fifth:
    environment:
"##;
    let nodes = extract_file("docker-compose.yml", src);
    assert_safe_nodes(&nodes, "docker-compose.yml");
    let keys: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvKey)
        .map(|n| n.name.as_str())
        .collect();
    for expected in ["API_KEY", "LIST_KEY", "A", "B", "C", "D", "E"] {
        assert!(
            keys.contains(&expected),
            "missing compose key {expected}: {keys:?}"
        );
    }
    for rejected in ["WEIRD", "9BAD", "3BAD", "ports"] {
        assert!(
            !keys.contains(&rejected),
            "invalid compose key {rejected} leaked: {keys:?}"
        );
    }
    for node in &nodes {
        assert!(
            node.detail.is_empty(),
            "compose values must never be stored: {node:?}"
        );
        assert!(!node.name.contains("secret"));
        assert!(!node.detail.contains("secret"));
    }
}

#[test]
fn adversarial_env_huge_values_are_never_retained() {
    let value = "SECRET_".repeat(20_000);
    let src = format!("LONG_KEY={value}\nNEXT=1\n");
    let nodes = extract_file(".env", &src);
    assert_safe_nodes(&nodes, ".env");
    let keys: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(keys, vec!["LONG_KEY", "NEXT"]);
    for node in &nodes {
        assert!(node.detail.is_empty());
        assert!(!node.id.contains("SECRET_"));
    }
}

#[test]
fn fuzz_env_and_compose_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!("BASE_KEY=1\n{}", fuzz_text(seed, 260));
        let env_nodes = extract_file(".env.fuzz", &input);
        assert_safe_nodes(&env_nodes, ".env.fuzz");
        for node in &env_nodes {
            assert!(node.detail.is_empty());
        }
        let yaml = format!(
            "services:\n  app:\n    environment:\n{}",
            fuzz_text(seed * 31, 200)
        );
        let compose_nodes = extract_file("docker-compose.yml", &yaml);
        assert_safe_nodes(&compose_nodes, "docker-compose.yml");
        for node in &compose_nodes {
            assert!(node.detail.is_empty());
        }
    }
}

// ----- GraphQL --------------------------------------------------------------

#[test]
fn adversarial_graphql_unterminated_strings_and_escaped_multibyte() {
    let inputs = [
        "type Query { a: String } # ok\n\"\"\"unterminated block description",
        "enum E { A B \"unterminated",
        "type Z { d: String @skip(if: true }",
        "type Y { c: String @deprecated(reason: \"\\é😀\") }",
        "input Filter { a: [String!",
        "scalar DateTime @specifiedBy(url: \"\\é😀\")",
        "type Broken { field: String @weird(one: [1, 2, 3, \"\\é😀\"",
    ];
    for input in inputs {
        let nodes = extract_file("schema/broken.graphql", input);
        assert_safe_nodes(&nodes, "schema/broken.graphql");
    }
}

#[test]
fn adversarial_graphql_deep_list_types_and_weird_scalars() {
    let deep = format!(
        "type Deep {{\n  value: {}String{}!\n}}\n",
        "[".repeat(150),
        "]".repeat(150)
    );
    let nodes = extract_file("schema/deep.graphql", &deep);
    assert_safe_nodes(&nodes, "schema/deep.graphql");
    assert_eq!(graphql_field(&nodes, "Deep.value").detail, "unknown[]");

    let weird = r##"
scalar WeirdScalar @specifiedBy(url: "https://example.com")
type Thing {
  id: ID!
  score: Float
  enabled: Boolean!
  meta: JSON
  custom: WeirdScalar
}
"##;
    let nodes = extract_file("schema/weird.graphql", weird);
    assert_safe_nodes(&nodes, "schema/weird.graphql");
    assert_eq!(graphql_field(&nodes, "WeirdScalar").detail, "WeirdScalar");
    assert_eq!(graphql_field(&nodes, "Thing.meta").detail, "object");
    assert_eq!(graphql_field(&nodes, "Thing.custom").detail, "WeirdScalar");
}

#[test]
fn adversarial_graphql_malformed_enums_directives_and_extensions() {
    let src = r##"
type Ext { a: String @deprecated(reason: "x") }
enum Weird {
  A
  B @deprecated
  "str"
  123
  ...
}
extend type Ext @weird(
union U =
interface I { id: ID! @foo(bar: [1, 2
"##;
    let nodes = extract_file("schema/weird.graphql", src);
    assert_safe_nodes(&nodes, "schema/weird.graphql");
    assert!(
        nodes
            .iter()
            .any(|n| n.kind == NodeKind::JsonField && n.name == "Weird" && n.shape == "enum"),
        "enum marker should be extracted: {nodes:?}"
    );
    let enum_node = graphql_field(&nodes, "Weird");
    assert!(enum_node.detail.contains('A'));
    assert!(enum_node.detail.contains('B'));
    assert_eq!(graphql_field(&nodes, "Ext.a").detail, "string");
}

#[test]
fn fuzz_graphql_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!("type F {{ id: ID! }}\n{}\n", fuzz_text(seed, 260));
        let nodes = extract_file("schema/fuzz.graphql", &input);
        assert_safe_nodes(&nodes, "schema/fuzz.graphql");
    }
}

// ----- OpenAPI / Swagger ----------------------------------------------------

#[test]
fn adversarial_openapi_malformed_json_and_yaml() {
    let json_inputs = [
        "",
        "{",
        "{\"openapi\": \"3.0.0\", \"components\": {\"schemas\": {",
        "null",
        "[]",
        "{\"openapi\":",
        "{\"openapi\":\"3.0.0\",\"components\":{\"schemas\":{\"X\":{\"properties\":{\"a\":}}}}}",
        "{\"openapi\":\"3.0.0\",\"components\":{\"schemas\":{\"X\":{\"type\":\"string\"}}}}} trailing",
        "{\"swagger\":\"2.0\",\"definitions\":{\"X\":{\"properties\":{\"a\":{\"type\":\"string\"}}}}}",
        "{\"openapi\":\"3.0.0\",\"components\":{\"schemas\":{\"X\":\"\\é😀\"}}}",
    ];
    for input in json_inputs {
        let nodes = extract_file("openapi.json", input);
        assert_safe_nodes(&nodes, "openapi.json");
    }

    let yaml_inputs = [
        "openapi: 3.0.0\ncomponents:\n  schemas:\n    X:\n      properties:\n        a:\n",
        "openapi: [unclosed\n",
        "openapi: 3.0.0\ncomponents: {schemas: {X: {properties: {a: {type: string}}}}}\n",
        "openapi: \"unterminated\n",
        "openapi: 3.0.0\n\tcomponents:\n",
        "openapi: 3.0.0\ncomponents:\n  schemas:\n    X: &anchor\n",
        "openapi: 3.0.0\ncomponents:\n  schemas:\n    X:\n      description: |\n        multi\n        line\n      properties: {id: {type: integer}}\n",
        "openapi: 3.0.0\ncomponents:\n  schemas:\n    X:\n      properties:\n        label: \"\\é😀\"\n",
    ];
    for input in yaml_inputs {
        let nodes = extract_file("openapi.yaml", input);
        assert_safe_nodes(&nodes, "openapi.yaml");
    }
}

#[test]
fn adversarial_openapi_deep_yaml_and_json_nesting_is_bounded() {
    let mut yaml = String::from("openapi: 3.0.0\ncomponents:\n  schemas:\n    X:\n");
    for i in 0..200 {
        yaml.push_str(&" ".repeat(6 + i * 2));
        yaml.push_str("a:\n");
    }
    let nodes = extract_file("openapi.yaml", &yaml);
    assert_safe_nodes(&nodes, "openapi.yaml");

    let deep_json = format!(
        "{{\"openapi\":\"3.0.0\",\"components\":{{\"schemas\":{{\"X\":{}{}}}}}}}",
        "[".repeat(500),
        "]".repeat(500)
    );
    let nodes = extract_file("openapi.json", &deep_json);
    assert_safe_nodes(&nodes, "openapi.json");
}

#[test]
fn adversarial_openapi_cyclic_allof_and_refs_terminate() {
    let src = r##"{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "A": { "allOf": [ { "$ref": "#/components/schemas/B" } ] },
      "B": { "allOf": [ { "$ref": "#/components/schemas/A" } ] },
      "C": { "$ref": "#/components/schemas/C" },
      "D": { "allOf": [ { "$ref": "#/components/schemas/E" }, { "$ref": "#/components/schemas/E" } ] },
      "E": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" } } }
    }
  }
}"##;
    let nodes = extract_file("openapi.json", src);
    assert_safe_nodes(&nodes, "openapi.json");
    assert_eq!(openapi_field(&nodes, "E.id").detail, "string");
    assert_eq!(openapi_field(&nodes, "E").shape, "schema");
    assert_eq!(openapi_field(&nodes, "D.id").detail, "string");
    assert_eq!(
        nodes
            .iter()
            .filter(|n| n.kind == NodeKind::JsonField && n.name == "E.id")
            .count(),
        1
    );
}

#[test]
fn adversarial_openapi_malformed_schema_shapes() {
    let src = r##"{
  "openapi": "3.0.0",
  "components": {
    "schemas": {
      "Odd": {
        "type": { "bad": true },
        "properties": {
          "a": { "type": ["string", "null", 42] },
          "b": { "enum": [1, "x", null] },
          "c": { "$ref": "#/components/schemas/" }
        }
      },
      "Empty": { "type": "object", "properties": [] },
      "Good": {
        "type": "object",
        "required": "id",
        "properties": { "id": { "type": "integer" } }
      }
    }
  }
}"##;
    let nodes = extract_file("openapi.json", src);
    assert_safe_nodes(&nodes, "openapi.json");
    assert_eq!(openapi_field(&nodes, "Good.id").detail, "number | null");
    assert_eq!(openapi_field(&nodes, "Odd.a").detail, "string | null");
    assert_eq!(openapi_field(&nodes, "Empty").shape, "schema");
}

#[test]
fn fuzz_openapi_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!(
            "{{\"openapi\":\"3.0.0\",\"components\":{{\"schemas\":{{\"X\":{{}}}}}}}}\n{}",
            fuzz_text(seed, 240)
        );
        let nodes = extract_file("openapi.json", &input);
        assert_safe_nodes(&nodes, "openapi.json");
        let yaml = format!("openapi: 3.0.0\n{}", fuzz_text(seed * 17, 220));
        let nodes = extract_file("openapi.yaml", &yaml);
        assert_safe_nodes(&nodes, "openapi.yaml");
    }
}

// ----- Protobuf -------------------------------------------------------------

#[test]
fn adversarial_proto_unterminated_and_escaped_lexemes() {
    let inputs = [
        "/* unterminated comment message X { string a = 1; }",
        "syntax = \"proto3",
        "message { string = ; }",
        "message M { oneof x { string a = 1",
        "enum E { A = 0; B = ; }",
        "message M { map<string, }",
        "message M { repeated group G = 1 { string a = 2; } }",
        "message M { optional string a = 1 [deprecated = true",
        "message M { string a = 1 [json_name = \"\\é😀\"]; }",
        "\0\0 message M { string a = 1; }",
    ];
    for input in inputs {
        let nodes = extract_file("proto/broken.proto", input);
        assert_safe_nodes(&nodes, "proto/broken.proto");
    }

    let escaped = "syntax = \"proto3\";\noption java_package = \"\\é😀\";\nmessage M {\n  string a = 1 [json_name = \"\\é😀\"];\n  int64 count = 2;\n}\n";
    let nodes = extract_file("proto/escaped.proto", escaped);
    assert_safe_nodes(&nodes, "proto/escaped.proto");
    assert_eq!(proto_field(&nodes, "M.a").detail, "string");
    assert_eq!(proto_field(&nodes, "M.count").detail, "number");
}

#[test]
fn adversarial_proto_deeply_nested_messages_is_bounded() {
    let depth = 1000;
    let mut src = String::new();
    for i in 0..depth {
        src.push_str(&format!("message M{i} {{\n"));
    }
    src.push_str("string leaf = 1;\n");
    for _ in 0..depth {
        src.push_str("}\n");
    }
    let nodes = extract_file("proto/deep.proto", &src);
    assert_safe_nodes(&nodes, "proto/deep.proto");
    assert_eq!(proto_field(&nodes, "M0").shape, "message");
}

#[test]
fn adversarial_proto_malformed_fields_maps_oneofs_enums() {
    let src = r##"
syntax = "proto3";

message M {
  string ok = 1;
  map<string, int64> meta = 2;
  oneof choice {
    string a = 3;
    bytes b = 4;
  }
  enum Inner {
    ZERO = 0;
    ONE = 1;
  }
  repeated int32 nums = 5;
}
"##;
    let nodes = extract_file("proto/mixed.proto", src);
    assert_safe_nodes(&nodes, "proto/mixed.proto");
    assert_eq!(proto_field(&nodes, "M").shape, "message");
    assert_eq!(proto_field(&nodes, "M.ok").detail, "string");
    assert_eq!(proto_field(&nodes, "M.meta").detail, "object");
    assert_eq!(proto_field(&nodes, "M.a").detail, "string | null");
    assert_eq!(proto_field(&nodes, "M.b").detail, "string | null");
    assert_eq!(proto_field(&nodes, "M.choice").shape, "oneof");
    assert_eq!(proto_field(&nodes, "M.choice").detail, "a|b");
    assert_eq!(proto_field(&nodes, "M.Inner").detail, "ZERO|ONE");
    assert_eq!(proto_field(&nodes, "M.nums").detail, "unknown[]");
}

#[test]
fn fuzz_proto_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let input = format!(
            "syntax = \"proto3\";\nmessage F {{ string id = 1; }}\n{}\n",
            fuzz_text(seed, 260)
        );
        let nodes = extract_file("proto/fuzz.proto", &input);
        assert_safe_nodes(&nodes, "proto/fuzz.proto");
    }
}

// ----- JSON Schema / Avro ---------------------------------------------------

#[test]
fn adversarial_json_schema_invalid_escapes_and_truncation() {
    let inputs = [
        "{\"a\": \"\\u12\"}",
        "{\"a\": \"\\uD800\"}",
        "{\"a\": \"\\uDC00\\uD800\"}",
        "{\"a\": \"\\q\"}",
        "{\"a\": \"\\é😀\"}",
        "{\"a\": \"unterminated",
        "{\"properties\": {\"a\": {\"type\": \"string\"}}",
        "{\"a\": /* unterminated comment",
        "{\"a\": // line comment with no newline",
        "{\"title\":\"X\",\"type\":\"object\",\"properties\":{\"id\":{\"type\":\"string\"}},\"required\":[\"id\"]",
        "\0\0",
    ];
    for input in inputs {
        let nodes = extract_file("contracts/broken.schema.json", input);
        assert_safe_nodes(&nodes, "contracts/broken.schema.json");
        assert!(nodes.iter().all(|n| n.kind == NodeKind::JsonField));
    }
}

#[test]
fn adversarial_json_schema_weird_keywords_and_combinators() {
    let deep_oneof = format!(
        "{}{}",
        "{\"oneOf\":[".repeat(60),
        "{\"type\":\"string\"}".to_string() + &"]}".repeat(60)
    );
    let src = format!(
        r##"{{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Thing",
  "type": "object",
  "required": "id",
  "properties": {{
    "id": {{"type": "integer"}},
    "odd": {{"type": ["string", "null", 42]}},
    "combo": {deep_oneof}
  }}
}}"##
    );
    let nodes = extract_file("contracts/thing.schema.json", &src);
    assert_safe_nodes(&nodes, "contracts/thing.schema.json");
    assert_eq!(schema_field(&nodes, "Thing").shape, "schema");
    assert_eq!(schema_field(&nodes, "Thing.id").detail, "number | null");

    let bom_comments = format!(
        "\u{feff}{}",
        r##"// generated contract
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "BomThing",
  "type": "object",
  "required": ["id"],
  "properties": {
    "id": { "type": "string" },
    "label": { "type": "string", "nullable": true },
    "raw": { "type": "string", "default": "é😀" }
  }
}"##
    );
    let nodes = extract_file("contracts/bom.schema.json", &bom_comments);
    assert_safe_nodes(&nodes, "contracts/bom.schema.json");
    assert_eq!(schema_field(&nodes, "BomThing.id").detail, "string");
    assert_eq!(
        schema_field(&nodes, "BomThing.label").detail,
        "string | null"
    );
}

#[test]
fn adversarial_avro_malformed_and_deep_unions() {
    let inputs = [
        "[]",
        "{\"type\":\"record\",\"name\":\"R\"}",
        "{\"type\":\"record\",\"name\":\"R\",\"fields\":\"not-an-array\"}",
        "{\"type\":\"record\",\"name\":\"R\",\"fields\":[{\"name\":\"a\",\"type\":[\"null\",]}]}",
        "{\"type\":\"record\",\"name\":\"R\",\"fields\":[\"not-a-field\",{\"type\":\"string\"}]}",
        "{\"type\":\"record\",\"name\":123,\"fields\":[{\"name\":\"a\",\"type\":\"string\"}]}",
        "{\"type\":\"record\",\"name\":\"R\",\"fields\":[{\"name\":\"a\",\"type\":{\"type\":\"bytes\",\"logicalType\":\"decimal\"}}]}",
        "{\"type\":\"record\",\"name\":\"R\",\"fields\":[{\"name\":\"a\",\"type\":{\"type\":\"\\é😀\"}}]}",
        "{\"type\":\"record\",\"name\":\"com.acme.\\é😀\",\"fields\":[{\"name\":\"id\",\"type\":\"long\"}]}",
    ];
    for input in inputs {
        let nodes = extract_file("contracts/broken.avsc", input);
        assert_safe_nodes(&nodes, "contracts/broken.avsc");
    }

    let deep_union = format!(
        "{{\"type\":\"record\",\"name\":\"R\",\"fields\":[{{\"name\":\"deep\",\"type\":{}{}}}]}}",
        "[\"null\",".repeat(90),
        "\"string\"".to_string() + &"]".repeat(90)
    );
    let nodes = extract_file("contracts/deep_union.avsc", &deep_union);
    assert_safe_nodes(&nodes, "contracts/deep_union.avsc");

    let valid = r##"{
  "type": "record",
  "name": "com.acme.Order",
  "fields": [
    { "name": "id", "type": "long" },
    { "name": "id", "type": "string" },
    { "name": "deep", "type": { "type": "array", "items": {
      "type": "record", "name": "Item", "fields": [
        { "name": "sku", "type": "string" }
      ]
    } } },
    "not-a-field"
  ]
}"##;
    let nodes = extract_file("contracts/order.avsc", valid);
    assert_safe_nodes(&nodes, "contracts/order.avsc");
    assert_eq!(schema_field(&nodes, "Order.id").detail, "number");
    assert_eq!(schema_field(&nodes, "Item.sku").detail, "string");
}

#[test]
fn fuzz_json_schema_and_avro_deterministic_corpus_never_panics() {
    for seed in 1..=12u64 {
        let fragment = fuzz_text(seed, 200);
        let js = format!(
            "{{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"title\":\"F\",\"properties\":{{\"a\":\"{}\"}}}}",
            fragment.replace('"', "")
        );
        let nodes = extract_file("contracts/fuzz.schema.json", &js);
        assert_safe_nodes(&nodes, "contracts/fuzz.schema.json");
        let avro = format!(
            "{{\"type\":\"record\",\"name\":\"R\",\"fields\":[{{\"name\":\"a\",\"type\":\"{}\"}}]}}",
            fragment.replace('"', "")
        );
        let nodes = extract_file("contracts/fuzz.avsc", &avro);
        assert_safe_nodes(&nodes, "contracts/fuzz.avsc");
    }
}

// ----- Cross-extractor dispatch / boundary fuzzing --------------------------

#[test]
fn adversarial_all_extractors_survive_empty_and_binary_garbage() {
    let files = [
        "web/x.ts",
        "src/x.rs",
        "app/x.py",
        "svc/x.go",
        "migrations/x.sql",
        "prisma/schema.prisma",
        ".env.example",
        "docker-compose.yml",
        "schema.graphql",
        "openapi.json",
        "openapi.yaml",
        "orders.proto",
        "contracts/x.schema.json",
        "contracts/x.avsc",
    ];
    for file in files {
        assert!(
            extract_file(file, "").is_empty(),
            "empty input must yield no nodes for {file}"
        );
        for garbage in ["\0\0\0", "\u{feff}", "   \n\t\n", "😀"] {
            let nodes = extract_file(file, garbage);
            assert_safe_nodes(&nodes, file);
        }
    }
}

#[test]
fn adversarial_handles_content_sniffing_edge_cases() {
    let openapi = r##"{"openapi":"3.0.0","components":{"schemas":{"X":{"type":"object","properties":{"id":{"type":"string"}}}}}}"##;
    let nodes = extract_file("config/weird.json", openapi);
    assert_safe_nodes(&nodes, "config/weird.json");
    assert!(nodes.iter().all(|n| n.lang == "openapi"));
    assert_eq!(openapi_field(&nodes, "X.id").detail, "string | null");

    let schema = r##"{"$schema":"https://json-schema.org/draft/2020-12/schema","title":"S","type":"object","properties":{"id":{"type":"string"}}}"##;
    let nodes = extract_file("contracts/thing.schema.json", schema);
    assert_safe_nodes(&nodes, "contracts/thing.schema.json");
    assert!(nodes.iter().all(|n| n.lang == "json_schema"));

    let proto_src = "message Upper { string id = 1; }";
    let nodes = extract_file("contracts/ORDERS.PROTO", proto_src);
    assert_safe_nodes(&nodes, "contracts/ORDERS.PROTO");
    assert_eq!(proto_field(&nodes, "Upper.id").detail, "string");

    let graphql_src = "type Upper { id: ID! }";
    let nodes = extract_file("schema/UPPER.GQL", graphql_src);
    assert_safe_nodes(&nodes, "schema/UPPER.GQL");
    assert_eq!(graphql_field(&nodes, "Upper.id").detail, "string");

    let avro_src = r##"{"type":"record","name":"R","fields":[{"name":"id","type":"long"}]}"##;
    let nodes = extract_file("contracts/FUZZ.AVSC", avro_src);
    assert_safe_nodes(&nodes, "contracts/FUZZ.AVSC");
    assert_eq!(schema_field(&nodes, "R.id").detail, "number");

    // Unknown extensions and unsupported contents must be ignored quietly.
    assert!(extract_file("notes.unknown", openapi).is_empty());
    assert!(extract_file(
        "package.json",
        r##"{"name":"pkg","properties":{"private":true}}"##
    )
    .is_empty());
}

#[test]
fn go_route_groups_chi_raw_literals_and_utf8_tags() {
    let src = r#"
package main

type User struct {
    Name  string `desc:"héllo" json:"café"`
    Email string `json:"email,omitempty"`
}

func routes(r *gin.Engine) {
    api := r.Group("/api")
    orders := api.Group("/orders")
    orders.Get("/v1", listOrders)
    r.Route("/admin", func(r chi.Router) {
        r.Post("/users", createUser)
    })
    r.Get(`/raw/path`, rawHandler)
    key := os.Getenv(`RAW_ENV_KEY`)
    _ = key
}
"#;
    let nodes = extract_file("main.go", src);
    let routes: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Route)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        routes.contains(&"GET /api/orders/v1"),
        "nested group route missing: {routes:?}"
    );
    assert!(
        routes.contains(&"POST /admin/users"),
        "closure Route group missing: {routes:?}"
    );
    assert!(routes.contains(&"GET /raw/path"), "raw route: {routes:?}");
    let fields: Vec<(&str, &str)> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| (n.name.as_str(), n.detail.as_str()))
        .collect();
    assert!(
        fields.contains(&("User.café", "string")),
        "utf8 json tag corrupted: {fields:?}"
    );
    assert!(
        fields.contains(&("User.email", "string")),
        "fields: {fields:?}"
    );
    assert!(
        nodes
            .iter()
            .any(|n| n.kind == NodeKind::EnvRead && n.name == "RAW_ENV_KEY"),
        "raw-string env read missing"
    );
}

#[test]
fn prisma_enums_strings_and_comments_do_not_corrupt_blocks() {
    let src = r#"
enum Role {
  USER
  ADMIN // trailing
}

model User {
  id    Int    @id
  role  Role   @map("user_role")
  tags  Role[]
  note  String @default("a } brace")
  email String
  // fakeField String @map("fake")
  @@map("users")
}
"#;
    let nodes = extract_file("prisma/schema.prisma", src);
    let cols: Vec<(&str, &str)> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column)
        .map(|n| (n.name.as_str(), n.detail.as_str()))
        .collect();
    assert!(
        cols.contains(&("users.user_role", "String")),
        "enum field should canonicalize to String: {cols:?}"
    );
    assert!(
        cols.contains(&("users.tags", "String[]")),
        "enum list should canonicalize to String[]: {cols:?}"
    );
    assert!(
        cols.contains(&("users.email", "String")),
        "brace inside string broke block_end: {cols:?}"
    );
    assert!(
        cols.iter().all(|(name, _)| *name != "users.fakefield"),
        "comment leaked field: {cols:?}"
    );
}

#[test]
fn env_compose_inline_and_quoted_entries() {
    let yml = r#"
services:
  api:
    environment: ["A=1,2", 'B=x,y', C=3]
  worker:
    environment:
      - "D=quoted"
      - 'E=1'
      - F
      - G: inline
"#;
    let nodes = extract_file("docker-compose.yml", yml);
    let keys: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvKey)
        .map(|n| n.name.as_str())
        .collect();
    for expected in ["A", "B", "C", "D", "E", "F", "G"] {
        assert!(keys.contains(&expected), "missing {expected} in {keys:?}");
    }
}

// ---------------------------------------------------------------------------
// Extractor hardening regressions
// ---------------------------------------------------------------------------

#[test]
fn prisma_block_comment_model_is_not_extracted() {
    let src = "/*\nmodel Fake {\n  id Int\n}\n*/\nmodel User {\n  id Int @id\n  email String\n}\n";
    let nodes = extract_file("prisma/schema.prisma", src);
    let cols: Vec<_> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(
        !cols.iter().any(|n| n.starts_with("fake.")),
        "commented-out model leaked: {cols:?}"
    );
    assert!(cols.contains(&"user.id"), "got: {cols:?}");
    assert!(cols.contains(&"user.email"), "got: {cols:?}");
}

#[test]
fn prisma_map_inside_trailing_comment_is_ignored() {
    let src = "model User {\n  id Int @id\n  email String // @map(\"wrong\")\n}\n";
    let nodes = extract_file("prisma/schema.prisma", src);
    let cols: Vec<_> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(cols.contains(&"user.email"), "got: {cols:?}");
    assert!(
        !cols.iter().any(|n| n.contains("wrong")),
        "comment @map leaked: {cols:?}"
    );
}

#[test]
fn prisma_field_line_numbers_anchor_on_field_name() {
    let src = "model User {\n  id Int @id\n  email String\n}\n";
    let nodes = extract_file("prisma/schema.prisma", src);
    let email = nodes
        .iter()
        .find(|n| n.name == "user.email")
        .expect("email column");
    assert_eq!(email.line, 3, "field line should be the field's own line");
    let id = nodes
        .iter()
        .find(|n| n.name == "user.id")
        .expect("id column");
    assert_eq!(id.line, 2);
}

#[test]
fn prisma_seam_ignore_suppresses_field_and_model() {
    let src = "model User {\n  id Int @id\n  // seam-ignore\n  passwordHash String\n  email String\n}\n// seam-ignore\nmodel Audit {\n  id Int @id\n}\n";
    let nodes = extract_file("prisma/schema.prisma", src);
    let cols: Vec<_> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(cols.contains(&"user.id"), "got: {cols:?}");
    assert!(cols.contains(&"user.email"), "got: {cols:?}");
    assert!(
        !cols.iter().any(|n| n.contains("password")),
        "ignored field leaked: {cols:?}"
    );
    assert!(
        !cols.iter().any(|n| n.starts_with("audit.")),
        "ignored model leaked: {cols:?}"
    );
}

#[test]
fn openapi_yaml_multiline_plain_scalar_does_not_truncate_document() {
    let src = "openapi: 3.0.0\ninfo:\n  title: Shop\n  description: this is a\n    multi-line description\ncomponents:\n  schemas:\n    User:\n      type: object\n      required: [id]\n      properties:\n        id:\n          type: string\n        email:\n          type: string\n";
    let nodes = extract_file("openapi.yaml", src);
    let names: Vec<_> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains(&"User.id"), "got: {names:?}");
    assert!(names.contains(&"User.email"), "got: {names:?}");
}

#[test]
fn openapi_yaml_wrapped_flow_sequence_keeps_required_list() {
    let src = "openapi: 3.0.0\ncomponents:\n  schemas:\n    User:\n      type: object\n      required: [id,\n        email]\n      properties:\n        id:\n          type: string\n        email:\n          type: string\n";
    let nodes = extract_file("openapi.yaml", src);
    let id = nodes
        .iter()
        .find(|n| n.name == "User.id")
        .expect("id field");
    let email = nodes
        .iter()
        .find(|n| n.name == "User.email")
        .expect("email field");
    assert_eq!(id.detail, "string", "required field must not be nullable");
    assert_eq!(
        email.detail, "string",
        "wrapped required entry must be honored"
    );
}

#[test]
fn ts_interface_extends_promotes_base_fields() {
    let src = "export interface Base { id: string; createdAt: string; }\nexport interface User extends Base { email: string; }\n";
    let nodes = extract_file("web/types.ts", src);
    let names: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect();
    for expected in ["User.email", "User.id", "User.createdAt"] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
}

#[test]
fn ts_interface_extends_reports_removed_inherited_field() {
    use seam_core::diff;
    use seam_core::ir::MismatchKind;
    let mut nodes = extract_file(
        "web/types.ts",
        "export interface Base { id: string; }\nexport interface User extends Base { email: string; }\n",
    );
    nodes.extend(extract_file(
        "src/user.rs",
        "#[derive(Serialize)]\npub struct User { pub email: String }\n",
    ));
    let mm = diff::verify(&nodes);
    assert!(
        mm.iter()
            .any(|m| m.kind == MismatchKind::FieldRemoved && m.message.contains("User.id")),
        "inherited field removal should surface; got: {mm:?}"
    );
}

#[test]
fn ts_named_intersection_promotes_referenced_fields() {
    let src =
        "export interface Base { id: string; }\nexport type User = Base & { email: string };\n";
    let nodes = extract_file("web/types.ts", src);
    let names: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect();
    assert!(names.contains(&"User.email"), "got: {names:?}");
    assert!(names.contains(&"User.id"), "got: {names:?}");
}

#[test]
fn ts_pick_utility_type_is_not_treated_as_inheritance() {
    let src = "export interface Base { id: string; }\nexport type PickUser = Pick<Base, \"id\">;\n";
    let nodes = extract_file("web/types.ts", src);
    let names: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect();
    assert!(names.contains(&"PickUser"), "got: {names:?}");
    assert!(
        !names.contains(&"PickUser.id"),
        "Pick<> must not promote Base members wholesale: {names:?}"
    );
}

#[test]
fn ts_interface_extends_cycle_terminates() {
    let src = "export interface A extends B { a: string; }\nexport interface B extends A { b: string; }\n";
    let nodes = extract_file("web/types.ts", src);
    let names: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect();
    assert!(names.contains(&"A.a"), "got: {names:?}");
    assert!(names.contains(&"A.b"), "got: {names:?}");
    assert!(names.contains(&"B.a"), "got: {names:?}");
    assert!(names.contains(&"B.b"), "got: {names:?}");
}

#[test]
fn go_unexported_fields_are_not_serialized() {
    let src = r##"
package models

type Order struct {
    ID       string `json:"id"`
    internal string `json:"internal"`
    secret   string `json:"secret"`
    Total    float64 `json:"total"`
}
"##;
    let nodes = extract_file("models/order.go", src);
    assert_eq!(go_field(&nodes, "Order.id").detail, "string");
    assert_eq!(go_field(&nodes, "Order.total").detail, "float64");
    assert_absent(&nodes, "Order.internal");
    assert_absent(&nodes, "Order.secret");
}

#[test]
fn go_unexported_fields_are_not_promoted_from_embedded_structs() {
    let src = r##"
package models

type base struct {
    id string `json:"id"`
}
type Order struct {
    base
    Total float64 `json:"total"`
}
"##;
    let nodes = extract_file("models/order.go", src);
    assert_eq!(go_field(&nodes, "Order.total").detail, "float64");
    assert_absent(&nodes, "Order.id");
}

#[test]
fn python_subclass_of_local_model_inherits_fields() {
    let src = r##"
from pydantic import BaseModel

class Base(BaseModel):
    id: str
    created_at: str

class User(Base):
    email: str
"##;
    let nodes = extract_file("app/models.py", src);
    for expected in ["User.id", "User.created_at", "User.email"] {
        assert!(
            nodes.iter().any(|n| n.name == expected),
            "missing {expected} in {:?}",
            nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>()
        );
    }
}

#[test]
fn python_multilevel_inheritance_and_override() {
    let src = r##"
from pydantic import BaseModel

class Base(BaseModel):
    id: str

class User(Base):
    id: int
    email: str

class Admin(User):
    level: int
"##;
    let nodes = extract_file("app/models.py", src);
    let admin_id: Vec<_> = nodes.iter().filter(|n| n.name == "Admin.id").collect();
    assert_eq!(admin_id.len(), 1, "override must emit once");
    assert_eq!(admin_id[0].detail, "int", "subclass override wins");
    assert!(nodes.iter().any(|n| n.name == "Admin.email"));
    assert!(nodes.iter().any(|n| n.name == "Admin.level"));
}

#[test]
fn python_inheritance_cycle_terminates() {
    let src = r##"
from pydantic import BaseModel

class A(BaseModel):
    a: str

class B(A):
    b: str
"##;
    let nodes = extract_file("app/models.py", src);
    assert!(nodes.iter().any(|n| n.name == "B.a"));
    assert!(nodes.iter().any(|n| n.name == "B.b"));
}

#[test]
fn python_plain_class_is_not_a_model() {
    let src = r##"
class Plain:
    x: int
"##;
    let nodes = extract_file("app/models.py", src);
    assert!(nodes.is_empty(), "plain class must not emit: {nodes:?}");
}

#[test]
fn env_multiline_quoted_value_does_not_leak_inner_keys() {
    let src = "PRIVATE_KEY=\"-----BEGIN KEY-----\nFOO=not_a_key\n-----END KEY-----\"\nREAL=1\n";
    let nodes = extract_file(".env", src);
    let keys: Vec<_> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(keys.contains(&"PRIVATE_KEY"), "got: {keys:?}");
    assert!(keys.contains(&"REAL"), "got: {keys:?}");
    assert!(
        !keys.contains(&"FOO"),
        "continuation line leaked as a key: {keys:?}"
    );
}

#[test]
fn env_single_line_quoted_value_still_extracted() {
    let src = "QUOTED=\"hello world\"\nAFTER=1\n";
    let nodes = extract_file(".env", src);
    let keys: Vec<_> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(keys, vec!["QUOTED", "AFTER"]);
}

#[test]
fn ts_interface_extends_multiple_bases() {
    let src = "export interface A { a: string; }\nexport interface B { b: string; }\nexport interface C extends A, B { c: string; }\n";
    let nodes = extract_file("web/types.ts", src);
    let names: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect();
    for expected in ["C.a", "C.b", "C.c"] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
}

#[test]
fn ts_inherited_fields_respect_seam_ignore() {
    let src = "export interface Base {\n  id: string;\n  // seam-ignore\n  secret: string;\n}\nexport interface User extends Base {\n  email: string;\n}\n";
    let nodes = extract_file("web/types.ts", src);
    let names: Vec<_> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField)
        .map(|n| n.name.as_str())
        .collect();
    assert!(names.contains(&"User.id"), "got: {names:?}");
    assert!(names.contains(&"User.email"), "got: {names:?}");
    assert!(
        !names.contains(&"User.secret"),
        "ignored base field leaked: {names:?}"
    );
}

#[test]
fn openapi_allof_single_member_resolves_type() {
    let src = r##"{"openapi":"3.0.0","components":{"schemas":{"User":{"type":"object","required":["score"],"properties":{"score":{"allOf":[{"type":"number"}],"nullable":true}}}}}}"##;
    let nodes = extract_file("openapi.json", src);
    let score = nodes
        .iter()
        .find(|n| n.name == "User.score")
        .expect("score field");
    assert_eq!(score.detail, "number | null");
}

#[test]
fn openapi_allof_ref_resolves_reference_name() {
    let src = r##"{"openapi":"3.0.0","components":{"schemas":{"Base":{"type":"object","properties":{"id":{"type":"string"}}},"User":{"type":"object","required":["ref"],"properties":{"ref":{"allOf":[{"$ref":"#/components/schemas/Base"}]}}}}}}"##;
    let nodes = extract_file("openapi.json", src);
    let field = nodes
        .iter()
        .find(|n| n.name == "User.ref")
        .expect("ref field");
    assert_eq!(field.detail, "Base");
}

#[test]
fn openapi_mixed_oneof_stays_unknown() {
    let src = r##"{"openapi":"3.0.0","components":{"schemas":{"User":{"type":"object","required":["mixed"],"properties":{"mixed":{"oneOf":[{"type":"string"},{"type":"number"}]}}}}}}"##;
    let nodes = extract_file("openapi.json", src);
    let field = nodes
        .iter()
        .find(|n| n.name == "User.mixed")
        .expect("mixed field");
    assert_eq!(field.detail, "unknown");
}

#[test]
fn ts_enum_emits_enum_and_value_nodes() {
    let src = "export enum Role {\n  ADMIN = \"admin\",\n  USER = \"user\",\n}\n";
    let nodes = extract_file("web/types.ts", src);
    let role = nodes
        .iter()
        .find(|n| n.name == "Role" && n.shape == "enum")
        .expect("enum node");
    assert_eq!(role.detail, "ADMIN|USER");
    for member in ["Role.ADMIN", "Role.USER"] {
        let node = nodes
            .iter()
            .find(|n| n.name == member && n.detail == "enum_value")
            .unwrap_or_else(|| panic!("missing enum value {member}"));
        assert_eq!(node.shape, "Role");
    }
}

#[test]
fn ts_enum_respects_seam_ignore() {
    let src =
        "export enum Role {\n  ADMIN = \"admin\",\n  // seam-ignore\n  HIDDEN = \"hidden\",\n}\n";
    let nodes = extract_file("web/types.ts", src);
    let names: Vec<_> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains(&"Role.ADMIN"), "got: {names:?}");
    assert!(
        !names.contains(&"Role.HIDDEN"),
        "ignored enum member leaked: {names:?}"
    );
    let role = nodes
        .iter()
        .find(|n| n.name == "Role" && n.shape == "enum")
        .expect("enum node");
    assert_eq!(role.detail, "ADMIN");
}

#[test]
fn ts_const_enum_is_extracted() {
    let src = "const enum Flags { A = 1, B = 2 }\n";
    let nodes = extract_file("web/types.ts", src);
    let flags = nodes
        .iter()
        .find(|n| n.name == "Flags" && n.shape == "enum")
        .expect("const enum node");
    assert_eq!(flags.detail, "A|B");
}
