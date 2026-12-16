use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct Order {
    pub id: String,
    pub customer_email: String,
    pub status: String,
    pub total_amount: i64,
    // Deliberate drift #2 (nullability): Option<String> is nullable, while the
    // frontend schema requires a plain `string`.
    pub coupon_code: Option<String>,
    // Deliberate drift #4 (type): integer cents on the wire, string in the UI.
    pub total_cents: i64,
    pub currency: String,
    pub items: Vec<OrderItem>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OrderItem {
    pub sku: String,
    pub quantity: i32,
    pub unit_price_cents: i64,
}

pub fn database_url() -> String {
    std::env::var("DATABASE_URL").expect("DATABASE_URL must be set")
}

pub fn stripe_api_key() -> String {
    // Deliberate drift #3 (missing env var): read here, absent from .env.example.
    std::env::var("STRIPE_API_KEY").expect("STRIPE_API_KEY must be set")
}

pub fn load_order_sql() -> &'static str {
    "SELECT id, customer_email, status, total_amount, total_cents, coupon_code, currency FROM orders WHERE id = $1"
}
