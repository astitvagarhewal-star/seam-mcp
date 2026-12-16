package gateway

import "os"

type OrderItem struct {
	SKU            string `json:"sku"`
	Quantity       int32  `json:"quantity"`
	UnitPriceCents int64  `json:"unit_price_cents"`
}

type Order struct {
	ID            string      `json:"id"`
	CustomerEmail string      `json:"customer_email"`
	Status        string      `json:"status"`
	TotalAmount   int64       `json:"total_amount"`
	// Deliberate drift #2 (nullability): pointer is nullable, UI requires string.
	CouponCode *string `json:"coupon_code"`
	// Deliberate drift #4 (type): int64 cents on the wire, string in the UI.
	TotalCents int64       `json:"total_cents"`
	Currency   string      `json:"currency"`
	Items      []OrderItem `json:"items"`
}

func QueueName() string {
	return os.Getenv("ORDER_QUEUE")
}

func Port() string {
	return os.Getenv("PORT")
}
