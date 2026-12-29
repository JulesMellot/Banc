-- A role for the camera assistants. SQLite cannot change a CHECK: both tables
-- are written again, with their rows and their numbers. The server applies the
-- migrations with the foreign keys off, or dropping `machines` would empty
-- every table that refers to it, and checks them before each commit.

CREATE TABLE machines_new (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    -- Ed25519 key, also the iroh identifier.
    public_key BLOB NOT NULL UNIQUE CHECK (length(public_key) = 32),
    os TEXT NOT NULL CHECK (os IN ('macos', 'windows', 'linux')),
    arch TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('workstation', 'depot', 'render')),
    user_name TEXT NOT NULL,
    person_role TEXT NOT NULL CHECK (person_role IN ('admin', 'editor', 'colorist', 'camera')),
    enrolled_at INTEGER NOT NULL,
    last_seen_at INTEGER,
    agent_version TEXT NOT NULL,
    os_version TEXT,
    hostname TEXT,
    resolve_edition TEXT CHECK (resolve_edition IN ('studio', 'free')),
    resolve_version TEXT,
    -- Last inventory received, as JSON.
    last_report TEXT,
    revoked_at INTEGER,
    numbered_folders INTEGER NOT NULL DEFAULT 0
        CHECK (numbered_folders IN (0, 1))
);

INSERT INTO machines_new (id, name, public_key, os, arch, role, user_name, person_role,
    enrolled_at, last_seen_at, agent_version, os_version, hostname, resolve_edition,
    resolve_version, last_report, revoked_at, numbered_folders)
SELECT id, name, public_key, os, arch, role, user_name, person_role,
    enrolled_at, last_seen_at, agent_version, os_version, hostname, resolve_edition,
    resolve_version, last_report, revoked_at, numbered_folders
FROM machines;

DROP TABLE machines;
ALTER TABLE machines_new RENAME TO machines;

CREATE TABLE invites_new (
    id INTEGER PRIMARY KEY,
    -- BLAKE3 of the token.
    token_hash BLOB NOT NULL UNIQUE,
    -- Who the invitation is for, shown in the admin.
    user_name TEXT NOT NULL,
    person_role TEXT NOT NULL CHECK (person_role IN ('admin', 'editor', 'colorist', 'camera')),
    machine_role TEXT NOT NULL CHECK (machine_role IN ('workstation', 'depot', 'render')),
    -- Admin key the invitation was made for (its fingerprint is in the link).
    admin_public_key BLOB NOT NULL,
    created_by INTEGER REFERENCES admins (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    used_at INTEGER,
    revoked_at INTEGER,
    machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL
);

INSERT INTO invites_new (id, token_hash, user_name, person_role, machine_role, admin_public_key,
    created_by, created_at, expires_at, used_at, revoked_at, machine_id)
SELECT id, token_hash, user_name, person_role, machine_role, admin_public_key,
    created_by, created_at, expires_at, used_at, revoked_at, machine_id
FROM invites;

DROP TABLE invites;
ALTER TABLE invites_new RENAME TO invites;
