CREATE TABLE IF NOT EXISTS agent_workspaces (
    session_id TEXT PRIMARY KEY NOT NULL,
    project_root TEXT NOT NULL,
    workspace_root TEXT NOT NULL,
    branch TEXT NOT NULL,
    port INTEGER NOT NULL,
    base_oid TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES agent_sessions(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS agent_workspaces_project
    ON agent_workspaces(project_root);
