-- 001: base commerce tables.
CREATE TYPE order_status AS ENUM ('pending', 'paid', 'shipped', 'cancelled');

CREATE TABLE orders (
  id UUID PRIMARY KEY,
  customer_email TEXT NOT NULL,
  status order_status NOT NULL DEFAULT 'pending',
  total_amount BIGINT NOT NULL,
  -- Deliberate drift #2 (nullability): nullable in the DB, required in the UI.
  coupon_code TEXT,
  -- Deliberate drift #4 (type): integer cents, declared as string in the UI.
  total_cents BIGINT NOT NULL
);

CREATE TABLE order_items (
  id BIGSERIAL PRIMARY KEY,
  order_id UUID NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
  sku TEXT NOT NULL,
  quantity INTEGER NOT NULL,
  unit_price_cents BIGINT NOT NULL,
  -- Composite constraint: must be skipped by the DDL parser.
  UNIQUE (order_id, sku)
);
