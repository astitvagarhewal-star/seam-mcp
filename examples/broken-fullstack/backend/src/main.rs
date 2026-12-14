use axum::{routing::get, Router};

mod db;
mod models;

use models::OrderResponse;

#[tokio::main]
async fn main() {
    let _db = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let _port = std::env::var("PORT").expect("PORT must be set");
    let _jwt = std::env::var("JWT_SECRET").expect("JWT_SECRET must be set");
    // BUG 3: API_KEY is read here but never defined in .env.example / docker-compose
    let _key = std::env::var("API_KEY").expect("API_KEY must be set");

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/orders", get(list_orders))
        .route("/api/orders/{id}", get(get_order));
    // BUG 2: there is no DELETE /api/orders/{id} route, but the frontend still calls it.
    let _ = app;
}

async fn health() -> &'static str {
    "ok"
}

async fn list_orders() -> axum::Json<Vec<OrderResponse>> {
    axum::Json(vec![])
}

#[get("/api/orders/{id}")]
async fn get_order(axum::extract::Path(id): axum::extract::Path<u64>) -> axum::Json<OrderResponse> {
    axum::Json(OrderResponse { id, total_amount: 9.99, status: "ok".to_string() })
}

// keep the module referenced
#[allow(dead_code)]
fn _use_db() {
    let _ = db::find_user_sql();
}
