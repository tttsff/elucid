CREATE TABLE IF NOT EXISTS language_servers (
    server_id TEXT PRIMARY KEY NOT NULL,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    command TEXT,
    updated_at_ms INTEGER NOT NULL
);
