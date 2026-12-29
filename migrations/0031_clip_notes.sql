-- What the team says of a clip (`banc_proto::note`), by its place in the
-- project: a note may come before the rush. `change` is new each time a row is
-- written, as in `clip_facts`.
CREATE TABLE clip_notes (
    change INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    -- `banc_proto::proxies::key_of_clip`.
    path_key TEXT NOT NULL,
    good INTEGER NOT NULL CHECK (good IN (0, 1)),
    text TEXT NOT NULL,
    -- One more at each change of the note.
    revision INTEGER NOT NULL,
    -- Who wrote last.
    machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    noted_at INTEGER NOT NULL,
    -- What Banc itself put on the clip in Resolve, and for which revision.
    resolve_revision INTEGER NOT NULL DEFAULT 0,
    resolve_flag INTEGER NOT NULL DEFAULT 0 CHECK (resolve_flag IN (0, 1)),
    resolve_text TEXT NOT NULL DEFAULT '',
    UNIQUE (project_id, path_key)
);
