CREATE TABLE IF NOT EXISTS actions (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    label TEXT NOT NULL,
    trigger_text TEXT,
    root_trace_ids TEXT NOT NULL,
    started_at_ms INTEGER NOT NULL,
    ended_at_ms INTEGER,
    duration_ms INTEGER,
    status TEXT NOT NULL,
    source_refs TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS action_traces (
    action_id TEXT NOT NULL REFERENCES actions(id) ON DELETE CASCADE,
    trace_id TEXT NOT NULL UNIQUE,
    PRIMARY KEY (action_id, trace_id)
);

CREATE TABLE IF NOT EXISTS steps (
    trace_id TEXT NOT NULL,
    span_id TEXT NOT NULL,
    action_id TEXT REFERENCES actions(id) ON DELETE CASCADE,
    parent_span_id TEXT,
    kind TEXT NOT NULL,
    stage TEXT NOT NULL,
    name TEXT NOT NULL,
    service TEXT,
    status TEXT NOT NULL,
    error TEXT,
    started_at_ms INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    attributes TEXT NOT NULL,
    source TEXT NOT NULL,
    source_resolution TEXT NOT NULL,
    call_site TEXT NOT NULL,
    frames TEXT NOT NULL,
    PRIMARY KEY (trace_id, span_id)
);

CREATE INDEX IF NOT EXISTS steps_action_started
    ON steps(action_id, started_at_ms);
