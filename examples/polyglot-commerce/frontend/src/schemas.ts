import { z } from "zod";

// Schema names intentionally mirror the backend structs (`Order` / `OrderItem`)
// so the cross-boundary diff can match them.
export const OrderItem = z.object({
  sku: z.string(),
  quantity: z.number(),
  unit_price_cents: z.number(),
});

export const Order = z.object({
  id: z.string(),
  customer_email: z.string(),
  status: z.string(),
  // Deliberate drift #1 (renamed field): backend/contract renamed this field to
  // `total_amount`, but the frontend still binds `total`.
  total: z.number(),
  // Deliberate drift #2 (nullability mismatch): backend marks `coupon_code`
  // nullable, but this schema requires a non-null string.
  coupon_code: z.string(),
  // Deliberate drift #4 (type mismatch): backend sends integer cents, while
  // the frontend declares a string.
  total_cents: z.string(),
  currency: z.string(),
  items: z.array(OrderItem),
});
