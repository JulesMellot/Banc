-- Links to watch an export in a browser, without an account.

CREATE TABLE review_links (
    -- Never used twice: a session of an old link must not open another one.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    -- BLAKE3 of the token in the address.
    token_hash BLOB NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    -- What the page shows: the names of the team stay in the team.
    title TEXT NOT NULL,
    -- argon2id. Without one, whoever has the address can watch.
    password_hash TEXT,
    created_by INTEGER REFERENCES admins (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    cut_at INTEGER,
    -- By someone outside of the team.
    watched_at INTEGER
);

CREATE INDEX review_links_project ON review_links (project_id);

-- The exports that a link shows. One never changes: a new export is another
-- version, and what was said of the first one stays with it.
CREATE TABLE review_versions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    link_id INTEGER NOT NULL REFERENCES review_links (id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number > 0),
    blob_id INTEGER NOT NULL REFERENCES blobs (id),
    -- As it was when it was added, with the timeline of the export.
    path TEXT NOT NULL,
    timeline TEXT,
    added_at INTEGER NOT NULL,
    -- Read in the file. Codecs as browsers name them (RFC 6381).
    video TEXT NOT NULL,
    sound TEXT,
    width INTEGER NOT NULL CHECK (width > 0),
    height INTEGER NOT NULL CHECK (height > 0),
    -- Frames per second, as a fraction.
    rate_num INTEGER NOT NULL CHECK (rate_num > 0),
    rate_den INTEGER NOT NULL CHECK (rate_den > 0),
    frames INTEGER NOT NULL CHECK (frames > 0),
    -- The time code of the first frame, counted in frames. NULL: the file
    -- does not say.
    start_frame INTEGER,
    drop_frame INTEGER NOT NULL DEFAULT 0 CHECK (drop_frame IN (0, 1)),
    UNIQUE (link_id, number),
    UNIQUE (link_id, blob_id)
);

CREATE INDEX review_versions_blob ON review_versions (blob_id);
