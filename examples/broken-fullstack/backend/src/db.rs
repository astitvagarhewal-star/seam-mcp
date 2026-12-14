// BUG 4: `name` was dropped from `users` by migration 002, but this query still selects it.
pub fn find_user_sql() -> &'static str {
    "SELECT id, name FROM users WHERE id = $1"
}
