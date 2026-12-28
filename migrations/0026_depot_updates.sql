-- Only depots running under the in-container supervisor advertise this.
CREATE TABLE depot_supervisors (
    machine_id INTEGER PRIMARY KEY REFERENCES machines(id) ON DELETE CASCADE
);

CREATE TABLE depot_updates (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    machine_id INTEGER NOT NULL REFERENCES machines(id) ON DELETE CASCADE,
    admin_id INTEGER NOT NULL,
    requested_at INTEGER NOT NULL,
    target TEXT NOT NULL,
    phase TEXT NOT NULL DEFAULT 'queued',
    finished_at INTEGER
);
CREATE UNIQUE INDEX one_depot_update ON depot_updates(machine_id) WHERE finished_at IS NULL;
CREATE INDEX depot_update_history ON depot_updates(machine_id, id);
