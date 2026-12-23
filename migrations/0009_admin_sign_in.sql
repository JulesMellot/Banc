-- Second factor and known browsers of the admins (section 2 of the plan).

-- BLAKE3 of the password printed by `--reset-password`, 120 random bits: it
-- signs in however slowed down the account is.
ALTER TABLE admins ADD COLUMN reset_hash BLOB;

-- The server needs the secret itself to compute the codes. While `enabled_at`
-- is null, the admin has not typed a code back yet, and none is asked for.
CREATE TABLE admin_totp (
    admin_id INTEGER PRIMARY KEY REFERENCES admins (id) ON DELETE CASCADE,
    secret BLOB NOT NULL CHECK (length(secret) = 20),
    -- 30-second step of the last code accepted: it never serves twice.
    last_step INTEGER NOT NULL DEFAULT 0,
    enabled_at INTEGER
);

-- BLAKE3 of the recovery codes left. A code used is deleted.
CREATE TABLE admin_recovery_codes (
    code_hash BLOB PRIMARY KEY,
    admin_id INTEGER NOT NULL REFERENCES admins (id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE INDEX admin_recovery_codes_admin ON admin_recovery_codes (admin_id);

-- Browsers that have signed in: other people's failures do not slow them
-- down. BLAKE3 of the cookie value.
CREATE TABLE admin_browsers (
    token_hash BLOB PRIMARY KEY,
    admin_id INTEGER NOT NULL REFERENCES admins (id) ON DELETE CASCADE,
    used_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE INDEX admin_browsers_admin ON admin_browsers (admin_id, used_at);
