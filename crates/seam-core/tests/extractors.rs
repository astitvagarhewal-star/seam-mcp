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
