use axum::{routing::get, routing::post, Json, Router, extract::Path};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
}

#[derive(Serialize, Deserialize)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub price: f64,
    pub in_stock: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Order {
    pub id: String,
    pub user_id: String,
    pub product_id: String,
    pub quantity: i32,
}

#[get("/api/users")]
async fn list_users() -> Json<Vec<User>> {
    Json(vec![])
}

#[get("/api/users/{id}")]
async fn get_user(Path(id): Path<String>) -> Json<User> {
    Json(User { id, name: "Test".to_string(), email: "test@example.com".to_string() })
}

#[get("/api/products")]
async fn list_products() -> Json<Vec<Product>> {
    Json(vec![])
}

#[get("/api/products/{id}")]
async fn get_product(Path(id): Path<String>) -> Json<Product> {
    Json(Product { id, name: "Test".to_string(), price: 9.99, in_stock: true })
}

#[get("/api/orders/{id}")]
async fn get_order(Path(id): Path<String>) -> Json<Order> {
    Json(Order { id, user_id: "user1".to_string(), product_id: "product1".to_string(), quantity: 1 })
}

#[post("/api/orders")]
async fn create_order(Json(order): Json<Order>) -> Json<Order> {
    Json(order)
}

#[tokio::main]
async fn main() {
    let app = Router::new()
        .route("/api/users", get(list_users))
        .route("/api/users/{id}", get(get_user))
        .route("/api/products", get(list_products))
        .route("/api/products/{id}", get(get_product))
        .route("/api/orders/{id}", get(get_order))
        .route("/api/orders", post(create_order));

    println!("Shared types service running");
    let _ = app;
}