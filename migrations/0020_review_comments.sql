-- What is said of an export, by those who have its link and by the team.

CREATE TABLE review_comments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- A version never changes, so a frame stays the picture it was.
    version_id INTEGER NOT NULL REFERENCES review_versions (id) ON DELETE CASCADE,
    -- The comment that this one answers. An answer has no answer.
    parent_id INTEGER REFERENCES review_comments (id) ON DELETE CASCADE,
    -- Written by someone with the link: the session it was written in.
    viewer BLOB CHECK (viewer IS NULL OR length(viewer) = 16),
    -- Written by the team.
    team INTEGER NOT NULL CHECK (team IN (0, 1)),
    admin_id INTEGER REFERENCES admins (id) ON DELETE SET NULL,
    -- As typed by a viewer, or the name of the admin, for the team alone.
    name TEXT NOT NULL,
    text TEXT NOT NULL,
    frame INTEGER NOT NULL CHECK (frame >= 0),
    -- JSON of `banc_proto::review::Drawing`.
    drawing TEXT,
    at INTEGER NOT NULL,
    done_at INTEGER,
    done_by INTEGER REFERENCES admins (id) ON DELETE SET NULL
);

CREATE INDEX review_comments_version ON review_comments (version_id);
CREATE INDEX review_comments_parent ON review_comments (parent_id);

-- The last comment that the team has seen.
ALTER TABLE review_links ADD COLUMN seen_comment INTEGER NOT NULL DEFAULT 0;
