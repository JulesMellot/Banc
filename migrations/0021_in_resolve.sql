-- When a file was last known to be in the Media Pool of the project of
-- Resolve. It is kept whatever becomes of the clip: one that a person
-- deleted, moved or renamed never comes back by itself.
ALTER TABLE project_files ADD COLUMN in_resolve_at INTEGER;

-- The machine whose turn it is to import, since the Media Pool is shared.
ALTER TABLE resolve_projects ADD COLUMN importer_id INTEGER
    REFERENCES machines (id) ON DELETE SET NULL;
ALTER TABLE resolve_projects ADD COLUMN importing_at INTEGER;
