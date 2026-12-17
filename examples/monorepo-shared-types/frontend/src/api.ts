import { User, Product, Order } from '../../packages/shared/src/types';

const API_BASE = 'http://localhost:8080';

// User endpoints
export async function getUser(id: string): Promise<User> {
  const res = await fetch(`${API_BASE}/users/${id}`);
  return res.json();
}

export async function listUsers(): Promise<User[]> {
  const res = await fetch(`${API_BASE}/users`);
  return res.json();
}

// Product endpoints
export async function getProduct(id: string): Promise<Product> {
  const res = await fetch(`${API_BASE}/products/${id}`);
  return res.json();
}

export async function listProducts(): Promise<Product[]> {
  const res = await fetch(`${API_BASE}/products`);
  return res.json();
}

// Order endpoints
export async function getOrder(id: string): Promise<Order> {
  const res = await fetch(`${API_BASE}/orders/${id}`);
  return res.json();
}

export async function createOrder(order: Omit<Order, 'id'>): Promise<Order> {
  const res = await fetch(`${API_BASE}/orders`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(order),
  });
  return res.json();
}