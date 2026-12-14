use serde::Serialize;

#[derive(Serialize)]
pub struct OrderResponse {
    pub id: u64,
    // BUG 1: the frontend interface expects `totalAmount`, but this serializes as `total_amount`
    pub total_amount: f64,
    pub status: String,
}
