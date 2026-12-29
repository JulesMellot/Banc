-- Each dated change of the version of Resolve, the last one being the one
-- that counts. Only facts: the step follows from them. The version and the
-- date come from the signed manifest, the rest is what happened here.
CREATE TABLE switchovers (
    id INTEGER PRIMARY KEY,
    version TEXT NOT NULL,
    at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    postponed_to INTEGER,
    cancelled_at INTEGER,
    -- People are asked to quit Resolve.
    closing_at INTEGER,
    -- The last connection to the library has ended, no other gets in.
    closed_at INTEGER,
    -- Why the backup did not succeed so far.
    failure TEXT,
    -- The backup a depot confirmed, and the file of the library inside.
    backup_id INTEGER,
    dump TEXT,
    opened_at INTEGER,
    -- The only machine let into the library until it is upgraded.
    upgrader INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    upgrading_at INTEGER,
    upgraded_at INTEGER
);
