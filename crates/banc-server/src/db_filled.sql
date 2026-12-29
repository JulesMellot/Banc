-- A database of migration 29, with at least a row in each table that refers to
-- a machine. Machine 7 is revoked: its history must stay too. Read by `db.rs`.
INSERT INTO admins (id, name, password_hash, created_at) VALUES (1, 'admin', 'x', 1);
INSERT INTO machines (id, name, public_key, os, arch, role, user_name, person_role, enrolled_at,
    last_seen_at, agent_version, os_version, hostname, resolve_edition, resolve_version,
    last_report, revoked_at, numbered_folders) VALUES
    (1, 'Station 1', zeroblob(32), 'macos', 'aarch64', 'workstation', 'Paul', 'admin', 10,
        20, '1.2.3', 'macOS 26.1', 'station-1', 'studio', '21.1', '{}', NULL, 1),
    (2, 'Station 2', randomblob(32), 'windows', 'x86_64', 'workstation', 'Léa', 'editor', 11,
        NULL, '1.2.3', NULL, NULL, NULL, NULL, NULL, NULL, 0),
    (4, 'NAS', randomblob(32), 'linux', 'x86_64', 'depot', 'NAS', 'editor', 12,
        21, '1.2.3', NULL, 'nas', NULL, NULL, NULL, NULL, 1),
    (7, 'Station 7', randomblob(32), 'linux', 'x86_64', 'workstation', 'Zoé', 'colorist', 13,
        22, '1.0.0', NULL, NULL, 'studio', '21.0', NULL, 30, 0);
INSERT INTO invites (id, token_hash, user_name, person_role, machine_role, admin_public_key,
    created_by, created_at, expires_at, used_at, revoked_at, machine_id) VALUES
    (1, randomblob(32), 'Paul', 'admin', 'workstation', zeroblob(32), 1, 5, 500, 10, NULL, 1),
    (3, randomblob(32), 'Zoé', 'colorist', 'workstation', zeroblob(32), NULL, 6, 500, 13, NULL, 7),
    (9, randomblob(32), 'Max', 'editor', 'render', zeroblob(32), 1, 7, 500, NULL, 8, NULL);
INSERT INTO blobs (id, hash, size, published_at) VALUES (1, printf('%064d', 1), 12, 40);
INSERT INTO clip_facts (blob_id, reader, facts) VALUES (1, 1, '{}');
INSERT INTO blob_locations (blob_id, machine_id, reported_at) VALUES (1, 1, 41), (1, 4, 42);
INSERT INTO damaged_copies (blob_id, machine_id, found_at) VALUES (1, 4, 43);
INSERT INTO backups (id, made_at, hash, size, admin_key, library)
    VALUES (1, 50, printf('%064d', 2), 9, zeroblob(32), 'none');
INSERT INTO backup_copies (backup_id, machine_id, confirmed_at) VALUES (1, 4, 51);
INSERT INTO depot_supervisors (machine_id) VALUES (4);
INSERT INTO depot_updates (machine_id, admin_id, requested_at, target) VALUES (4, 1, 52, '1.2.4');
INSERT INTO diagnostics (received_at, producer, machine_id, component, level, run, seq, event)
    VALUES (53, 1, 1, 'agent', 'info', 1, 1, '{}');
INSERT INTO events (at, actor, kind, machine_id) VALUES
    (54, 'admin:1', 'machine_revoked', 7), (55, 'server', 'started', NULL);
INSERT INTO machine_packages (machine_id, report, reported_at) VALUES (1, '{}', 56);
INSERT INTO news (machine_id, at, event) VALUES (2, 57, '{}');
INSERT INTO projects (id, uid, name, name_key, created_by, created_at)
    VALUES (1, 'uid', 'Film', 'film', 7, 60);
INSERT INTO project_files (id, project_id, path, path_key, blob_id, revision, change)
    VALUES (1, 1, 'a', 'a', 1, 1, 1);
INSERT INTO project_file_revisions (file_id, revision, blob_id, machine_id, published_at)
    VALUES (1, 1, 1, 7, 61);
INSERT INTO project_versions (project_id, number, blob_id, machine_id, published_at, comment)
    VALUES (1, 1, 1, 7, 62, '');
INSERT INTO render_jobs (project_id, version, timeline, preset, own_only, asked_by, asked_at,
    machine_id) VALUES (1, 1, 'Montage', 'H.264', 0, 2, 63, 1);
INSERT INTO resolve_projects (project_id, resolve_id, name, machine_id, at, importer_id)
    VALUES (1, 'r', 'Film', 1, 64, 2);
INSERT INTO erasures (id, project_id, payload, signature, received_at) VALUES (1, 1, '{}', 's', 65);
INSERT INTO erasure_depots (erasure_id, machine_id, done_at) VALUES (1, 4, 66);
INSERT INTO switchovers (version, at, created_at, upgrader) VALUES ('21.2', 70, 67, 1);
