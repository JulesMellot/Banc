-- The published `.drp` files of a project. A version is never changed nor
-- replaced.
CREATE TABLE project_versions (
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number > 0),
    blob_id INTEGER NOT NULL REFERENCES blobs (id),
    machine_id INTEGER NOT NULL REFERENCES machines (id),
    published_at INTEGER NOT NULL,
    comment TEXT NOT NULL,
    -- The version it started from, if any.
    base INTEGER CHECK (base < number),
    PRIMARY KEY (project_id, number)
) WITHOUT ROWID;

CREATE INDEX project_versions_blob ON project_versions (blob_id);
