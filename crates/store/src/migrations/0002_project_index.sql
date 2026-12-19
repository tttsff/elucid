CREATE TABLE IF NOT EXISTS projects (
    root TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    include_excluded INTEGER NOT NULL DEFAULT 0,
    user_excluded TEXT NOT NULL DEFAULT '[]',
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    indexed_at_ms INTEGER
);

CREATE TABLE IF NOT EXISTS project_index_files (
    project_root TEXT NOT NULL REFERENCES projects(root) ON DELETE CASCADE,
    path TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (project_root, path)
);

CREATE TABLE IF NOT EXISTS project_index_nodes (
    project_root TEXT NOT NULL REFERENCES projects(root) ON DELETE CASCADE,
    id TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (project_root, id)
);

CREATE TABLE IF NOT EXISTS project_index_edges (
    project_root TEXT NOT NULL REFERENCES projects(root) ON DELETE CASCADE,
    from_id TEXT NOT NULL,
    to_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (project_root, from_id, to_id, kind)
);

CREATE TABLE IF NOT EXISTS project_index_providers (
    project_root TEXT NOT NULL REFERENCES projects(root) ON DELETE CASCADE,
    id TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (project_root, id)
);

CREATE TABLE IF NOT EXISTS project_index_errors (
    project_root TEXT NOT NULL REFERENCES projects(root) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (project_root, ordinal)
);
