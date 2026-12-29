-- The queue of renders (section 9 of the plan). A job is data: names that the
-- machine compares with those of Resolve, never a path nor a command.
CREATE TABLE render_jobs (
    -- Never used twice: a late word about a deleted job must not reach
    -- another one.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    -- Checked before each start, and no foreign key: the job then says why
    -- it failed.
    version INTEGER NOT NULL CHECK (version > 0),
    timeline TEXT NOT NULL,
    preset TEXT NOT NULL,
    not_before INTEGER,
    own_only INTEGER NOT NULL,
    asked_by INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    asked_at INTEGER NOT NULL,
    state TEXT NOT NULL DEFAULT 'waiting'
        CHECK (state IN ('waiting', 'running', 'done', 'failed', 'cancelled')),
    machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    -- How many times a machine took it, and how many disappeared with it.
    attempt INTEGER NOT NULL DEFAULT 0,
    losses INTEGER NOT NULL DEFAULT 0,
    failure TEXT,
    ended_at INTEGER
);
