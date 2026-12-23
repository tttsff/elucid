-- Phase 3 agent profile, memory, import and skill-preference storage.
--
-- Every object is created without IF NOT EXISTS: a conflict with an already
-- present object hard-fails the migration, the Store rolls the whole migration
-- back and keeps the failed version out of schema_migrations. There is no down
-- migration; rollback is the pre-migration backup and downgrade is unsupported.

CREATE TABLE agent_profile (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    content TEXT NOT NULL CHECK (
        length(content) >= 1 AND length(content) <= 4000
    ),
    content_hash TEXT NOT NULL CHECK (length(content_hash) = 64),
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE import_batches (
    id TEXT PRIMARY KEY NOT NULL,
    source_format TEXT NOT NULL CHECK (length(source_format) >= 1),
    source_version INTEGER NOT NULL,
    source_digest TEXT NOT NULL CHECK (length(source_digest) = 64),
    source_label TEXT,
    target_mapping TEXT NOT NULL CHECK (json_valid(target_mapping)),
    imported_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL CHECK (expires_at_ms > imported_at_ms),
    status TEXT NOT NULL CHECK (status IN ('applied', 'undone')),
    profile_replaced INTEGER NOT NULL DEFAULT 0 CHECK (profile_replaced IN (0, 1)),
    previous_profile_content TEXT CHECK (
        previous_profile_content IS NULL
        OR (length(previous_profile_content) >= 1
            AND length(previous_profile_content) <= 4000)
    ),
    profile_post_hash TEXT CHECK (
        profile_post_hash IS NULL OR length(profile_post_hash) = 64
    ),
    pins_applied INTEGER NOT NULL DEFAULT 0 CHECK (pins_applied IN (0, 1)),
    entry_count INTEGER NOT NULL DEFAULT 0 CHECK (entry_count >= 0),
    CHECK (
        (profile_replaced = 0 AND profile_post_hash IS NULL)
        OR (profile_replaced = 1 AND profile_post_hash IS NOT NULL)
    ),
    CHECK (
        previous_profile_content IS NULL OR profile_replaced = 1
    )
);

CREATE TABLE memory_entries (
    id TEXT PRIMARY KEY NOT NULL,
    scope TEXT NOT NULL CHECK (scope IN ('global', 'project')),
    project_root TEXT,
    category TEXT NOT NULL CHECK (
        category IN ('preference', 'fact', 'lesson', 'decision')
    ),
    title TEXT NOT NULL CHECK (length(title) >= 1 AND length(title) <= 200),
    content TEXT NOT NULL CHECK (
        length(content) >= 1 AND length(content) <= 8000
    ),
    tags TEXT NOT NULL CHECK (
        json_valid(tags) AND json_type(tags) = 'array'
    ),
    pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
    origin TEXT NOT NULL CHECK (origin IN ('user', 'agent', 'import')),
    source_session_id TEXT,
    source_label TEXT,
    content_hash TEXT NOT NULL CHECK (length(content_hash) = 64),
    import_batch_id TEXT REFERENCES import_batches(id) ON DELETE SET NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    last_used_at_ms INTEGER,
    CHECK (
        (scope = 'global' AND project_root IS NULL)
        OR (scope = 'project' AND project_root IS NOT NULL
            AND length(project_root) >= 1)
    )
);

CREATE TABLE memory_proposals (
    id TEXT PRIMARY KEY NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('add', 'update', 'remove')),
    target_id TEXT REFERENCES memory_entries(id) ON DELETE CASCADE,
    base_hash TEXT CHECK (base_hash IS NULL OR length(base_hash) = 64),
    scope TEXT NOT NULL CHECK (scope IN ('global', 'project')),
    project_root TEXT,
    category TEXT CHECK (
        category IS NULL
        OR category IN ('preference', 'fact', 'lesson', 'decision')
    ),
    title TEXT CHECK (
        title IS NULL OR (length(title) >= 1 AND length(title) <= 200)
    ),
    content TEXT CHECK (
        content IS NULL OR (length(content) >= 1 AND length(content) <= 8000)
    ),
    tags TEXT NOT NULL CHECK (
        json_valid(tags) AND json_type(tags) = 'array'
    ),
    pinned INTEGER CHECK (pinned IS NULL OR pinned IN (0, 1)),
    origin TEXT NOT NULL CHECK (origin IN ('user', 'agent', 'import')),
    source_session_id TEXT,
    source_label TEXT,
    created_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL CHECK (expires_at_ms > created_at_ms),
    CHECK (
        (scope = 'global' AND project_root IS NULL)
        OR (scope = 'project' AND project_root IS NOT NULL
            AND length(project_root) >= 1)
    ),
    CHECK (
        (action = 'add' AND target_id IS NULL AND base_hash IS NULL)
        OR (action IN ('update', 'remove')
            AND target_id IS NOT NULL AND base_hash IS NOT NULL)
    ),
    CHECK (
        action = 'remove'
        OR (category IS NOT NULL AND title IS NOT NULL
            AND content IS NOT NULL AND pinned IS NOT NULL)
    )
);

CREATE TABLE import_batch_items (
    batch_id TEXT NOT NULL REFERENCES import_batches(id) ON DELETE CASCADE,
    entry_id TEXT NOT NULL,
    scope TEXT NOT NULL CHECK (scope IN ('global', 'project')),
    project_root TEXT,
    title TEXT NOT NULL CHECK (length(title) >= 1 AND length(title) <= 200),
    initial_content_hash TEXT NOT NULL CHECK (length(initial_content_hash) = 64),
    initial_updated_at_ms INTEGER NOT NULL,
    initial_pinned INTEGER NOT NULL CHECK (initial_pinned IN (0, 1)),
    PRIMARY KEY (batch_id, entry_id),
    CHECK (
        (scope = 'global' AND project_root IS NULL)
        OR (scope = 'project' AND project_root IS NOT NULL
            AND length(project_root) >= 1)
    )
);

CREATE TABLE skill_roots (
    id TEXT PRIMARY KEY NOT NULL,
    scope TEXT NOT NULL CHECK (scope IN ('project', 'user')),
    project_root TEXT,
    kind TEXT NOT NULL CHECK (length(kind) >= 1),
    path TEXT NOT NULL CHECK (length(path) >= 1),
    read_only INTEGER NOT NULL DEFAULT 1 CHECK (read_only IN (0, 1)),
    added_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    CHECK (
        (scope = 'project' AND project_root IS NOT NULL
            AND length(project_root) >= 1)
        OR (scope = 'user' AND project_root IS NULL)
    )
);

CREATE TABLE skill_preferences (
    key TEXT PRIMARY KEY NOT NULL,
    scope TEXT NOT NULL CHECK (scope IN (
        'project_native', 'project_cross_client', 'project_optional',
        'user_native', 'user_cross_client', 'user_optional', 'bundled'
    )),
    project_root TEXT,
    root_id TEXT REFERENCES skill_roots(id) ON DELETE CASCADE,
    relative_path TEXT NOT NULL CHECK (length(relative_path) >= 1),
    name TEXT NOT NULL CHECK (length(name) >= 1),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    manifest_digest TEXT CHECK (
        manifest_digest IS NULL OR length(manifest_digest) = 64
    ),
    manifest TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(manifest)),
    pinned_at_ms INTEGER,
    reviewed_at_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    CHECK (
        (scope IN ('project_native', 'project_cross_client', 'project_optional')
            AND project_root IS NOT NULL AND length(project_root) >= 1)
        OR (scope IN ('user_native', 'user_cross_client', 'user_optional',
                'bundled')
            AND project_root IS NULL)
    ),
    CHECK (
        (scope IN ('project_optional', 'user_optional') AND root_id IS NOT NULL)
        OR (scope IN ('project_native', 'project_cross_client', 'user_native',
                'user_cross_client', 'bundled')
            AND root_id IS NULL)
    ),
    CHECK (
        enabled = 0
        OR scope = 'bundled'
        OR (manifest_digest IS NOT NULL AND pinned_at_ms IS NOT NULL)
    )
);

CREATE VIRTUAL TABLE memory_entries_fts USING fts5(
    title,
    content,
    tags,
    content='memory_entries',
    content_rowid='rowid',
    tokenize='unicode61'
);

CREATE TRIGGER memory_entries_fts_ai AFTER INSERT ON memory_entries BEGIN
    INSERT INTO memory_entries_fts(rowid, title, content, tags)
    VALUES (new.rowid, new.title, new.content, new.tags);
END;

CREATE TRIGGER memory_entries_fts_ad AFTER DELETE ON memory_entries BEGIN
    INSERT INTO memory_entries_fts(memory_entries_fts, rowid, title, content, tags)
    VALUES ('delete', old.rowid, old.title, old.content, old.tags);
END;

CREATE TRIGGER memory_entries_fts_au
AFTER UPDATE OF title, content, tags ON memory_entries BEGIN
    INSERT INTO memory_entries_fts(memory_entries_fts, rowid, title, content, tags)
    VALUES ('delete', old.rowid, old.title, old.content, old.tags);
    INSERT INTO memory_entries_fts(rowid, title, content, tags)
    VALUES (new.rowid, new.title, new.content, new.tags);
END;

CREATE VIRTUAL TABLE agent_messages_fts USING fts5(
    content,
    content='agent_messages',
    content_rowid='rowid',
    tokenize='unicode61'
);

INSERT INTO agent_messages_fts(rowid, content)
SELECT rowid, content FROM agent_messages
WHERE role IN ('user', 'assistant');

CREATE TRIGGER agent_messages_fts_ai AFTER INSERT ON agent_messages
WHEN new.role IN ('user', 'assistant') BEGIN
    INSERT INTO agent_messages_fts(rowid, content)
    VALUES (new.rowid, new.content);
END;

CREATE TRIGGER agent_messages_fts_ad AFTER DELETE ON agent_messages
WHEN old.role IN ('user', 'assistant') BEGIN
    INSERT INTO agent_messages_fts(agent_messages_fts, rowid, content)
    VALUES ('delete', old.rowid, old.content);
END;

CREATE TRIGGER agent_messages_fts_au
AFTER UPDATE OF role, content ON agent_messages BEGIN
    INSERT INTO agent_messages_fts(agent_messages_fts, rowid, content)
    SELECT 'delete', old.rowid, old.content
    WHERE old.role IN ('user', 'assistant');
    INSERT INTO agent_messages_fts(rowid, content)
    SELECT new.rowid, new.content
    WHERE new.role IN ('user', 'assistant');
END;

CREATE INDEX memory_entries_content_hash
    ON memory_entries(content_hash);

CREATE INDEX memory_entries_scope_project_updated
    ON memory_entries(scope, project_root, updated_at_ms DESC);

CREATE INDEX memory_entries_scope_project_category
    ON memory_entries(scope, project_root, category);

CREATE INDEX memory_entries_import_batch
    ON memory_entries(import_batch_id);

CREATE INDEX memory_proposals_scope_project_created
    ON memory_proposals(scope, project_root, created_at_ms ASC);

CREATE INDEX memory_proposals_target
    ON memory_proposals(target_id);

CREATE INDEX memory_proposals_expires
    ON memory_proposals(expires_at_ms);

CREATE INDEX import_batches_expires
    ON import_batches(expires_at_ms);

CREATE INDEX import_batch_items_entry
    ON import_batch_items(entry_id);

CREATE INDEX skill_roots_project
    ON skill_roots(project_root, scope);

CREATE UNIQUE INDEX skill_roots_scope_project_path
    ON skill_roots(scope, COALESCE(project_root, ''), path);

CREATE INDEX skill_preferences_root
    ON skill_preferences(root_id);

CREATE INDEX skill_preferences_scope_project
    ON skill_preferences(scope, project_root);
