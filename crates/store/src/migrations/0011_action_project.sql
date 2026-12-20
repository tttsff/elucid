ALTER TABLE actions ADD COLUMN project_root TEXT;

UPDATE actions
SET project_root = (
    SELECT run_sessions.project_root
    FROM run_sessions
    WHERE run_sessions.session_id = actions.session_id
)
WHERE project_root IS NULL;

CREATE INDEX actions_project_started
    ON actions(project_root, started_at_ms DESC);
