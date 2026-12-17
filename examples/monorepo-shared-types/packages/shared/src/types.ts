/**
 * Shared types package - used by both backend and frontend
 * This file demonstrates zero false positives when types are aligned
 */

export interface User {
  id: string;
  name: string;
  email: string;
}

export interface Product {
  id: string;
  name: string;
  price: number;
  inStock: boolean;
}

export interface Order {
  id: string;
  userId: string;
  productId: string;
  quantity: number;
}