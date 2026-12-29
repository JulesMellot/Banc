-- Schema obtained after all migrations.
-- Written by `cargo xtask schema`, do not edit by hand.

CREATE TABLE admin_browsers (
    token_hash BLOB PRIMARY KEY,
    admin_id INTEGER NOT NULL REFERENCES admins (id) ON DELETE CASCADE,
    used_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE INDEX admin_browsers_admin ON admin_browsers (admin_id, used_at);

CREATE TABLE admin_recovery_codes (
    code_hash BLOB PRIMARY KEY,
    admin_id INTEGER NOT NULL REFERENCES admins (id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE INDEX admin_recovery_codes_admin ON admin_recovery_codes (admin_id);

CREATE TABLE admin_sessions (
    -- BLAKE3 of the cookie value: a database leak does not give sessions.
    token_hash BLOB PRIMARY KEY,
    admin_id INTEGER NOT NULL REFERENCES admins (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE INDEX admin_sessions_admin ON admin_sessions (admin_id);

CREATE TABLE admin_totp (
    admin_id INTEGER PRIMARY KEY REFERENCES admins (id) ON DELETE CASCADE,
    secret BLOB NOT NULL CHECK (length(secret) = 20),
    -- 30-second step of the last code accepted: it never serves twice.
    last_step INTEGER NOT NULL DEFAULT 0,
    enabled_at INTEGER
);

CREATE TABLE admins (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    -- argon2id, PHC string format.
    password_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL
, reset_hash BLOB);

CREATE TABLE backup_copies (
    backup_id INTEGER NOT NULL REFERENCES backups (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    confirmed_at INTEGER NOT NULL,
    PRIMARY KEY (backup_id, machine_id)
) WITHOUT ROWID;

CREATE TABLE backups (
    -- Never used twice: a late word about an old one must not reach another.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    made_at INTEGER NOT NULL,
    hash TEXT UNIQUE NOT NULL CHECK (length(hash) = 64),
    size INTEGER NOT NULL CHECK (size > 0),
    -- The only key that opens it.
    admin_key BLOB NOT NULL CHECK (length(admin_key) = 32),
    -- The backup of the shared library inside, as JSON.
    library TEXT NOT NULL
);

CREATE TABLE blob_locations (
    blob_id INTEGER NOT NULL REFERENCES blobs (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    reported_at INTEGER NOT NULL, checked_at INTEGER,
    PRIMARY KEY (blob_id, machine_id)
) WITHOUT ROWID;

CREATE INDEX blob_locations_machine ON blob_locations (machine_id);

CREATE TABLE blobs (
    id INTEGER PRIMARY KEY,
    hash TEXT UNIQUE NOT NULL CHECK (length(hash) = 64),
    size INTEGER NOT NULL CHECK (size >= 0),
    published_at INTEGER NOT NULL
, offloaded_at INTEGER);

CREATE TABLE cache_files (
    blob_id INTEGER PRIMARY KEY REFERENCES blobs (id) ON DELETE CASCADE,
    complete INTEGER NOT NULL DEFAULT 0 CHECK (complete IN (0, 1)),
    -- When it last received something.
    changed_at INTEGER NOT NULL,
    -- The depot does not count.
    requested_at INTEGER NOT NULL,
    requests INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE clip_facts (
    change INTEGER PRIMARY KEY AUTOINCREMENT,
    blob_id INTEGER UNIQUE NOT NULL REFERENCES blobs (id) ON DELETE CASCADE,
    -- `banc_proto::clip::READER` of what read it.
    reader INTEGER NOT NULL,
    facts TEXT NOT NULL
);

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

CREATE TABLE damaged_copies (
    blob_id INTEGER NOT NULL REFERENCES blobs (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    found_at INTEGER NOT NULL,
    PRIMARY KEY (blob_id, machine_id)
) WITHOUT ROWID;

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

CREATE INDEX depot_update_history ON depot_updates(machine_id, id);

CREATE UNIQUE INDEX one_depot_update ON depot_updates(machine_id) WHERE finished_at IS NULL;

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

CREATE INDEX diagnostics_machine ON diagnostics (machine_id, id);

CREATE INDEX diagnostics_producer ON diagnostics (producer, id);

CREATE INDEX diagnostics_received ON diagnostics (received_at);

CREATE TABLE erasure_depots (
    erasure_id INTEGER NOT NULL REFERENCES erasures (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    done_at INTEGER NOT NULL,
    PRIMARY KEY (erasure_id, machine_id)
) WITHOUT ROWID;

CREATE TABLE erasure_files (
    erasure_id INTEGER NOT NULL REFERENCES erasures (id) ON DELETE CASCADE,
    hash TEXT NOT NULL CHECK (length(hash) = 64),
    size INTEGER NOT NULL CHECK (size >= 0),
    PRIMARY KEY (erasure_id, hash)
) WITHOUT ROWID;

CREATE TABLE erasures (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL UNIQUE REFERENCES projects (id) ON DELETE CASCADE,
    -- The exact bytes that were signed.
    payload TEXT NOT NULL,
    -- JSON.
    signature TEXT NOT NULL,
    received_at INTEGER NOT NULL
);

CREATE TABLE events (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    -- `admin:<id>`, `machine:<id>` or `server`.
    actor TEXT NOT NULL,
    kind TEXT NOT NULL,
    machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    -- JSON.
    detail TEXT NOT NULL DEFAULT '{}'
);

CREATE INDEX events_at ON events (at);

CREATE TABLE "invites" (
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

CREATE TABLE machine_packages (
    machine_id INTEGER PRIMARY KEY REFERENCES machines (id) ON DELETE CASCADE,
    -- JSON.
    report TEXT NOT NULL,
    reported_at INTEGER NOT NULL
);

CREATE TABLE "machines" (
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

CREATE TABLE manifest_draft (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- JSON.
    content TEXT NOT NULL,
    updated_by INTEGER REFERENCES admins (id) ON DELETE SET NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE manifests (
    version INTEGER PRIMARY KEY,
    -- The exact bytes that were signed.
    payload TEXT NOT NULL,
    -- JSON.
    signature TEXT NOT NULL,
    published_by INTEGER REFERENCES admins (id) ON DELETE SET NULL,
    published_at INTEGER NOT NULL
);

CREATE TABLE news (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    -- JSON, see `banc_proto::news::Event`.
    event TEXT NOT NULL
);

CREATE INDEX news_machine ON news (machine_id, id);

CREATE TABLE package_files (
    blake3 TEXT PRIMARY KEY,
    -- Name of the file when it was uploaded.
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    uploaded_by INTEGER REFERENCES admins (id) ON DELETE SET NULL,
    uploaded_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE project_file_revisions (
    file_id INTEGER NOT NULL REFERENCES project_files (id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    blob_id INTEGER NOT NULL REFERENCES blobs (id),
    machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    published_at INTEGER NOT NULL, restored_from INTEGER, timeline TEXT, on_proxies INTEGER,
    PRIMARY KEY (file_id, revision)
) WITHOUT ROWID;

CREATE INDEX project_file_revisions_blob ON project_file_revisions (blob_id);

CREATE TABLE project_files (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    -- Lowercase path, for the same reason as projects.name_key.
    path_key TEXT NOT NULL,
    blob_id INTEGER NOT NULL REFERENCES blobs (id),
    revision INTEGER NOT NULL,
    change INTEGER NOT NULL, retired_at INTEGER, in_resolve_at INTEGER, proxy_clip_at INTEGER, proxy_replaced_at INTEGER,
    UNIQUE (project_id, path_key)
);

CREATE INDEX project_files_blob ON project_files (blob_id);

CREATE INDEX project_files_change ON project_files (project_id, change);

CREATE TABLE project_templates (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    settings TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE project_versions (
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number > 0),
    blob_id INTEGER NOT NULL REFERENCES blobs (id),
    machine_id INTEGER NOT NULL REFERENCES machines (id),
    published_at INTEGER NOT NULL,
    comment TEXT NOT NULL,
    -- The version it started from, if any.
    base INTEGER CHECK (base < number),
    PRIMARY KEY (project_id, number)
) WITHOUT ROWID;

CREATE INDEX project_versions_blob ON project_versions (blob_id);

CREATE TABLE projects (
    id INTEGER PRIMARY KEY,
    -- Random: tells apart two projects of the same number on two servers.
    uid TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    -- Lowercase name: the project is a folder, and macOS and Windows ignore
    -- case.
    name_key TEXT NOT NULL UNIQUE,
    created_by INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    -- Position of the last change, the cursor of the machines.
    last_change INTEGER NOT NULL DEFAULT 0
, template TEXT, title TEXT, title_key TEXT, archived_at INTEGER, final_version INTEGER, erased_at INTEGER, opened_at INTEGER, matched_version INTEGER, matched_at INTEGER, layout TEXT NOT NULL DEFAULT 'classic'
    CHECK (layout IN ('classic', 'numbered')));

CREATE UNIQUE INDEX projects_title ON projects (title_key);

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
, missing TEXT);

CREATE TABLE resolve_projects (
    project_id INTEGER PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    resolve_id TEXT UNIQUE,
    name TEXT,
    machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    at INTEGER NOT NULL
, importer_id INTEGER
    REFERENCES machines (id) ON DELETE SET NULL, importing_at INTEGER);

CREATE TABLE restores (
    id INTEGER PRIMARY KEY,
    restored_at INTEGER NOT NULL,
    made_at INTEGER NOT NULL
);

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

CREATE INDEX review_comments_parent ON review_comments (parent_id);

CREATE INDEX review_comments_version ON review_comments (version_id);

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
, seen_comment INTEGER NOT NULL DEFAULT 0, untold_since INTEGER, watched_direct INTEGER NOT NULL DEFAULT 0
    CHECK (watched_direct IN (0, 1)));

CREATE INDEX review_links_project ON review_links (project_id);

CREATE TABLE review_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    direct INTEGER NOT NULL CHECK (direct IN (0, 1))
);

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

CREATE TABLE server_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    public_url TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE switchovers (
    id INTEGER PRIMARY KEY,
    version TEXT NOT NULL,
    at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    postponed_to INTEGER,
    cancelled_at INTEGER,
    -- People are asked to quit Resolve.
    closing_at INTEGER,
    -- The last connection to the library has ended, no other gets in.
    closed_at INTEGER,
    -- Why the backup did not succeed so far.
    failure TEXT,
    -- The backup a depot confirmed, and the file of the library inside.
    backup_id INTEGER,
    dump TEXT,
    opened_at INTEGER,
    -- The only machine let into the library until it is upgraded.
    upgrader INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    upgrading_at INTEGER,
    upgraded_at INTEGER
);

CREATE TABLE team (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    admin_public_key BLOB NOT NULL CHECK (length(admin_public_key) = 32),
    updated_at INTEGER NOT NULL
);

CREATE TABLE traffic (
    month INTEGER NOT NULL,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    direct INTEGER NOT NULL DEFAULT 0,
    relayed INTEGER NOT NULL DEFAULT 0,
    cached INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (month, project_id)
) WITHOUT ROWID;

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
, language TEXT NOT NULL DEFAULT 'fr');

CREATE TABLE webhook_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    event TEXT NOT NULL,
    -- On its way. After a restart nobody knows whether it arrived.
    sending INTEGER NOT NULL DEFAULT 0
);
