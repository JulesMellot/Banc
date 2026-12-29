-- What the camera wrote in a clip (`banc_proto::clip`), once per content. It
-- goes away with the content. `change` is new each time a row is written, and
-- never used twice: the workstations read what is after the last one they saw.
CREATE TABLE clip_facts (
    change INTEGER PRIMARY KEY AUTOINCREMENT,
    blob_id INTEGER UNIQUE NOT NULL REFERENCES blobs (id) ON DELETE CASCADE,
    -- `banc_proto::clip::READER` of what read it.
    reader INTEGER NOT NULL,
    facts TEXT NOT NULL
);
