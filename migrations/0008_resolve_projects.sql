-- Opening projects in Resolve (sections 4 and 6 of the plan). The settings
-- are the JSON of `banc_proto::template::Template`.
CREATE TABLE project_templates (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    settings TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

-- Copied from the template when the project is created: a later change of
-- the template does not concern it.
ALTER TABLE projects ADD COLUMN template TEXT;

-- The project of Resolve that goes with each project. While `resolve_id` is
-- null, `machine_id` alone may create it, for a few minutes after `at`.
CREATE TABLE resolve_projects (
    project_id INTEGER PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    resolve_id TEXT UNIQUE,
    name TEXT,
    machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    at INTEGER NOT NULL
);
