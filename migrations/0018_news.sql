-- What a workstation still has to tell its person: a render that ended, a
-- file that two people changed. The numbers are never used twice, since the
-- workstations remember the last one they saw.
CREATE TABLE news (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    -- JSON, see `banc_proto::news::Event`.
    event TEXT NOT NULL
);
CREATE INDEX news_machine ON news (machine_id, id);

-- Where the server also sends them, a single row at most. The address is a
-- secret: it is only read to send, and never shown again.
CREATE TABLE webhook (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    service TEXT NOT NULL,
    url TEXT NOT NULL,
    -- Whether the names of people, projects and files go with it.
    names INTEGER NOT NULL,
    sent_at INTEGER,
    -- The last failure, forgotten once a message arrives.
    failed_at INTEGER,
    failure TEXT
);

-- What waits for the webhook. Empty when there is none.
CREATE TABLE webhook_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    event TEXT NOT NULL,
    -- On its way. After a restart nobody knows whether it arrived.
    sending INTEGER NOT NULL DEFAULT 0
);
