-- Shared projects (sections 3 and 5 of the plan). The class of a file
-- follows from its path, so it is not stored.
CREATE TABLE projects (
    id INTEGER PRIMARY KEY,
    -- Random: tells apart two projects of the same number on two servers.
    uid TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    -- Lowercase name: the project is a folder, and macOS and Windows ignore
    -- case.
    name_key TEXT NOT NULL UNIQUE,
    created_by INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    -- Position of the last change, the cursor of the machines.
    last_change INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE project_files (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    -- Lowercase path, for the same reason as projects.name_key.
    path_key TEXT NOT NULL,
    blob_id INTEGER NOT NULL REFERENCES blobs (id),
    revision INTEGER NOT NULL,
    change INTEGER NOT NULL,
    UNIQUE (project_id, path_key)
);

CREATE INDEX project_files_change ON project_files (project_id, change);
CREATE INDEX project_files_blob ON project_files (blob_id);

-- Every content a path has had.
CREATE TABLE project_file_revisions (
    file_id INTEGER NOT NULL REFERENCES project_files (id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    blob_id INTEGER NOT NULL REFERENCES blobs (id),
    machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    published_at INTEGER NOT NULL,
    PRIMARY KEY (file_id, revision)
) WITHOUT ROWID;
