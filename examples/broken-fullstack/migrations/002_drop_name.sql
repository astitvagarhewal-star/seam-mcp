-- BUG 4 (producer side): drops users.name while backend/src/db.rs still selects it
ALTER TABLE users DROP COLUMN name;
