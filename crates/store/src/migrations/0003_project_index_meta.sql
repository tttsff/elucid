CREATE TABLE IF NOT EXISTS project_index_meta (
    project_root TEXT PRIMARY KEY NOT NULL REFERENCES projects(root) ON DELETE CASCADE,
    files_count INTEGER NOT NULL,
    nodes_count INTEGER NOT NULL,
    edges_count INTEGER NOT NULL,
    providers_count INTEGER NOT NULL,
    errors_count INTEGER NOT NULL
);

INSERT INTO project_index_meta (
    project_root,
    files_count,
    nodes_count,
    edges_count,
    providers_count,
    errors_count
)
SELECT
    p.root,
    (SELECT COUNT(*) FROM project_index_files f WHERE f.project_root = p.root),
    (SELECT COUNT(*) FROM project_index_nodes n WHERE n.project_root = p.root),
    (SELECT COUNT(*) FROM project_index_edges e WHERE e.project_root = p.root),
    (SELECT COUNT(*) FROM project_index_providers pr WHERE pr.project_root = p.root),
    (SELECT COUNT(*) FROM project_index_errors er WHERE er.project_root = p.root)
FROM projects p
WHERE p.indexed_at_ms IS NOT NULL;
