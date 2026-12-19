CREATE TABLE search_chunks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_root TEXT NOT NULL REFERENCES projects(root) ON DELETE CASCADE,
    chunk_id TEXT NOT NULL,
    path TEXT NOT NULL,
    language TEXT,
    kind TEXT NOT NULL,
    symbol_name TEXT,
    qualified_name TEXT,
    origin TEXT,
    confidence TEXT,
    start_line INTEGER NOT NULL,
    end_line INTEGER NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    document TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    tokens TEXT NOT NULL,
    UNIQUE (project_root, chunk_id)
);

CREATE INDEX search_chunks_project_path ON search_chunks(project_root, path);

CREATE VIRTUAL TABLE search_chunks_fts USING fts5(
    tokens,
    content='search_chunks',
    content_rowid='id',
    tokenize='unicode61'
);

CREATE TRIGGER search_chunks_ai AFTER INSERT ON search_chunks BEGIN
    INSERT INTO search_chunks_fts(rowid, tokens) VALUES (new.id, new.tokens);
END;

CREATE TRIGGER search_chunks_ad AFTER DELETE ON search_chunks BEGIN
    INSERT INTO search_chunks_fts(search_chunks_fts, rowid, tokens)
    VALUES ('delete', old.id, old.tokens);
END;

CREATE TRIGGER search_chunks_au AFTER UPDATE ON search_chunks BEGIN
    INSERT INTO search_chunks_fts(search_chunks_fts, rowid, tokens)
    VALUES ('delete', old.id, old.tokens);
    INSERT INTO search_chunks_fts(rowid, tokens) VALUES (new.id, new.tokens);
END;

CREATE TABLE search_vectors (
    project_root TEXT NOT NULL REFERENCES projects(root) ON DELETE CASCADE,
    chunk_id TEXT NOT NULL,
    model_id TEXT NOT NULL,
    model_version TEXT NOT NULL,
    prompt_version TEXT NOT NULL,
    dimension INTEGER NOT NULL,
    content_hash TEXT NOT NULL,
    vector BLOB NOT NULL,
    PRIMARY KEY (
        project_root,
        chunk_id,
        model_id,
        model_version,
        prompt_version
    )
);

CREATE INDEX search_vectors_project_model
    ON search_vectors(project_root, model_id, model_version, prompt_version);

CREATE TABLE search_settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
