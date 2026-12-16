import { z } from "zod";
import * as v from "valibot";

export const OrderLineSchema = z.object({
  sku: z.string(),
  quantity: z.number(),
  unitPriceCents: z.number(),
});

export const OrderSchema = z.object({
  id: z.string(),
  customerEmail: z.string().email(),
  status: z.enum(["PENDING", "PAID", "SHIPPED"]),
  lines: z.array(OrderLineSchema),
  metadata: z.record(z.string(), z.string()),
  createdAt: z.iso.datetime(),
  shippingAddress: z.object({
    line1: z.string(),
    city: z.string(),
    countryCode: z.string(),
  }),
  couponCode: z.string().optional(),
  fraudFingerprint: z.string(), // seam-ignore
}).extend({
  trackingUrl: z.string().url().optional(),
});

export const CreateOrderInputSchema = v.object({
  customerEmail: v.pipe(v.string(), v.email()),
  lines: v.array(
    v.object({
      sku: v.string(),
      quantity: v.pipe(v.number(), v.minValue(1)),
    }),
  ),
  couponCode: v.optional(v.string()),
});

export const OrderSummarySchema = v.pick(
  v.object({
    id: v.string(),
    customerEmail: v.string(),
    status: v.picklist(["PENDING", "PAID", "SHIPPED"]),
    fraudFingerprint: v.string(),
  }),
  ["id", "customerEmail", "status"],
);
