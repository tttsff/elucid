CREATE TABLE lsp_project_servers (
    project_root TEXT NOT NULL,
    server_id TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0,
    command TEXT,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_root, server_id),
    FOREIGN KEY (project_root) REFERENCES projects(root) ON DELETE CASCADE
);

CREATE TABLE lsp_project_trust (
    project_root TEXT NOT NULL,
    server_id TEXT NOT NULL,
    decision TEXT NOT NULL CHECK (decision IN ('granted', 'declined')),
    command_fingerprint TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_root, server_id),
    FOREIGN KEY (project_root, server_id)
        REFERENCES lsp_project_servers(project_root, server_id) ON DELETE CASCADE
);
