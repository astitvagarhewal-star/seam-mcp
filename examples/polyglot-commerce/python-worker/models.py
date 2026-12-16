import os
from typing import Optional

from pydantic import BaseModel


class Order(BaseModel):
    id: str
    customer_email: str
    status: str
    total_amount: int
    # Deliberate drift #2 (nullability): nullable in the worker, required in UI.
    coupon_code: Optional[str] = None
    # Deliberate drift #4 (type): integer cents, string in the frontend schema.
    total_cents: int
    currency: str
    items: list[OrderItem]


class OrderItem(BaseModel):
    sku: str
    quantity: int
    unit_price_cents: int


def redis_url() -> str:
    return os.getenv("REDIS_URL", "redis://localhost:6379/0")
