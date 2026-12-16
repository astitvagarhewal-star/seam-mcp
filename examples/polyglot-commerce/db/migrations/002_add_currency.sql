-- 002: add currency to orders (shows ALTER TABLE ADD COLUMN replay).
ALTER TABLE orders ADD COLUMN IF NOT EXISTS currency CHAR(3) NOT NULL DEFAULT 'USD';
