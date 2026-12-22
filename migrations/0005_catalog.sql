-- The VPS knows content identifiers and locations, never a local path.
CREATE TABLE blobs (
    id INTEGER PRIMARY KEY,
    hash TEXT UNIQUE NOT NULL CHECK (length(hash) = 64),
    size INTEGER NOT NULL CHECK (size >= 0),
    published_at INTEGER NOT NULL
);
CREATE TABLE blob_locations (
    blob_id INTEGER NOT NULL REFERENCES blobs (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    reported_at INTEGER NOT NULL,
    PRIMARY KEY (blob_id, machine_id)
) WITHOUT ROWID;
CREATE INDEX blob_locations_machine ON blob_locations (machine_id);
