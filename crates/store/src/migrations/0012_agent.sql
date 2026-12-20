CREATE TABLE IF NOT EXISTS agent_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    project_root TEXT NOT NULL,
    title TEXT NOT NULL,
    mode TEXT NOT NULL,
    provider_id TEXT,
    model TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS agent_sessions_project_updated
    ON agent_sessions(project_root, updated_at_ms DESC);

CREATE TABLE IF NOT EXISTS agent_messages (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    metadata TEXT,
    created_at_ms INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES agent_sessions(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS agent_messages_session_order
    ON agent_messages(session_id, created_at_ms ASC);

CREATE TABLE IF NOT EXISTS agent_file_changes (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL,
    tool_call_id TEXT NOT NULL,
    path TEXT NOT NULL,
    action TEXT NOT NULL,
    before_hash TEXT,
    after_hash TEXT,
    before_content TEXT,
    after_content TEXT,
    created_at_ms INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES agent_sessions(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS agent_file_changes_session_order
    ON agent_file_changes(session_id, created_at_ms ASC);

CREATE INDEX IF NOT EXISTS agent_file_changes_path_order
    ON agent_file_changes(path, created_at_ms DESC);
