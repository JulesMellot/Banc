-- Projects put away, and those whose content was deleted.

ALTER TABLE projects ADD COLUMN archived_at INTEGER;
-- The version to start from when it opens in Resolve again.
ALTER TABLE projects ADD COLUMN final_version INTEGER;
-- Its content was deleted. The row stays: its name is a folder on the
-- workstations, and another project must not take it.
ALTER TABLE projects ADD COLUMN erased_at INTEGER;
-- Last time a workstation said that it had the project open in Resolve.
ALTER TABLE projects ADD COLUMN opened_at INTEGER;
-- A workstation compared this version with the project in Resolve, then.
ALTER TABLE projects ADD COLUMN matched_version INTEGER;
ALTER TABLE projects ADD COLUMN matched_at INTEGER;

-- What an admin ordered to delete, for the depots.
CREATE TABLE erasures (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL UNIQUE REFERENCES projects (id) ON DELETE CASCADE,
    -- The exact bytes that were signed.
    payload TEXT NOT NULL,
    -- JSON.
    signature TEXT NOT NULL,
    received_at INTEGER NOT NULL
);

CREATE TABLE erasure_files (
    erasure_id INTEGER NOT NULL REFERENCES erasures (id) ON DELETE CASCADE,
    hash TEXT NOT NULL CHECK (length(hash) = 64),
    size INTEGER NOT NULL CHECK (size >= 0),
    PRIMARY KEY (erasure_id, hash)
) WITHOUT ROWID;

-- The depots that did it.
CREATE TABLE erasure_depots (
    erasure_id INTEGER NOT NULL REFERENCES erasures (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    done_at INTEGER NOT NULL,
    PRIMARY KEY (erasure_id, machine_id)
) WITHOUT ROWID;

CREATE INDEX project_file_revisions_blob ON project_file_revisions (blob_id);
