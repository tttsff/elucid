CREATE TABLE run_sessions (
    session_id TEXT PRIMARY KEY NOT NULL,
    project_root TEXT NOT NULL,
    plan_json TEXT NOT NULL,
    state TEXT NOT NULL,
    started_at_ms INTEGER NOT NULL,
    finished_at_ms INTEGER,
    error TEXT
);

CREATE INDEX run_sessions_project_started
    ON run_sessions(project_root, started_at_ms DESC);
