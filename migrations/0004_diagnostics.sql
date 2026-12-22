-- Separate retention from the permanent audit trail. Producer 0 is the
-- server, even when it logs an event about a particular machine.
CREATE TABLE diagnostics (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    received_at INTEGER NOT NULL,
    producer INTEGER NOT NULL,
    machine_id INTEGER REFERENCES machines (id) ON DELETE CASCADE,
    component TEXT NOT NULL,
    level TEXT NOT NULL,
    run INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    event TEXT NOT NULL,
    UNIQUE (producer, component, run, seq)
);
CREATE INDEX diagnostics_received ON diagnostics (received_at);
CREATE INDEX diagnostics_producer ON diagnostics (producer, id);
CREATE INDEX diagnostics_machine ON diagnostics (machine_id, id);
