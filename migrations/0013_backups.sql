-- The backups of the server (section 5 of the plan). Their content is sealed
-- for the admin key and waits in a file until the depots have it.
CREATE TABLE backups (
    -- Never used twice: a late word about an old one must not reach another.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    made_at INTEGER NOT NULL,
    hash TEXT UNIQUE NOT NULL CHECK (length(hash) = 64),
    size INTEGER NOT NULL CHECK (size > 0),
    -- The only key that opens it.
    admin_key BLOB NOT NULL CHECK (length(admin_key) = 32),
    -- The backup of the shared library inside, as JSON.
    library TEXT NOT NULL
);

-- The depots that wrote it and read it again.
CREATE TABLE backup_copies (
    backup_id INTEGER NOT NULL REFERENCES backups (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    confirmed_at INTEGER NOT NULL,
    PRIMARY KEY (backup_id, machine_id)
) WITHOUT ROWID;

-- Each return to a backup. The workstations then read the lists again.
CREATE TABLE restores (
    id INTEGER PRIMARY KEY,
    restored_at INTEGER NOT NULL,
    made_at INTEGER NOT NULL
);

-- When this machine last read the whole file and found it intact.
ALTER TABLE blob_locations ADD COLUMN checked_at INTEGER;

-- Copies found damaged, until the same machine has the file again.
CREATE TABLE damaged_copies (
    blob_id INTEGER NOT NULL REFERENCES blobs (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    found_at INTEGER NOT NULL,
    PRIMARY KEY (blob_id, machine_id)
) WITHOUT ROWID;
