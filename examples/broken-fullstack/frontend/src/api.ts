import axios from "axios";

const API_BASE = process.env.API_BASE_URL ?? "http://localhost:8080";

export interface OrderResponse {
  id: number;
  // BUG 1: backend Serde struct serializes this field as `total_amount`
  totalAmount: number;
  status: string;
}

export async function getOrder(id: number): Promise<OrderResponse> {
  const res = await fetch(`/api/orders/${id}`);
  return res.json();
}

// BUG 2: calls DELETE /api/orders/{id}, which the backend does not define
export async function deleteOrder(id: number): Promise<void> {
  await axios.delete(`/api/orders/${id}`);
}

export const base = API_BASE;
