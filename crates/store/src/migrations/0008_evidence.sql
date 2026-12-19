ALTER TABLE actions ADD COLUMN root_provenance TEXT;

ALTER TABLE steps ADD COLUMN links TEXT NOT NULL DEFAULT '[]';
ALTER TABLE steps ADD COLUMN language TEXT;
ALTER TABLE steps ADD COLUMN process_id TEXT;
ALTER TABLE steps ADD COLUMN adapter TEXT;
ALTER TABLE steps ADD COLUMN raw_evidence TEXT;
ALTER TABLE steps ADD COLUMN value_refs TEXT NOT NULL DEFAULT '[]';

CREATE TABLE IF NOT EXISTS payloads (
    hash TEXT PRIMARY KEY NOT NULL,
    media_type TEXT,
    content BLOB NOT NULL,
    truncated INTEGER NOT NULL,
    redaction TEXT NOT NULL
);
