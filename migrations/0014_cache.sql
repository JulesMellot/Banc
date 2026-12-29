-- The files the VPS keeps until the depot has them. The row comes before the
-- first byte of a file, and holds its place in the quota. A row that is not
-- complete is a reception to resume. Never a copy: nothing that looks for
-- the copies of a file reads this table.
CREATE TABLE cache_files (
    blob_id INTEGER PRIMARY KEY REFERENCES blobs (id) ON DELETE CASCADE,
    complete INTEGER NOT NULL DEFAULT 0 CHECK (complete IN (0, 1)),
    -- When it last received something.
    changed_at INTEGER NOT NULL,
    -- The depot does not count.
    requested_at INTEGER NOT NULL,
    requests INTEGER NOT NULL DEFAULT 0
);

-- Bytes received by the machines, per project and month (202612), directly,
-- through the relay or from the cache. The last two leave the VPS.
CREATE TABLE traffic (
    month INTEGER NOT NULL,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    direct INTEGER NOT NULL DEFAULT 0,
    relayed INTEGER NOT NULL DEFAULT 0,
    cached INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (month, project_id)
) WITHOUT ROWID;
