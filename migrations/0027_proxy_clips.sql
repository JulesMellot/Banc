-- When a clip of the Media Pool was made from this proxy, for want of its
-- original. As long as `proxy_replaced_at` is NULL, the clip has not received
-- the original. Both stay whatever becomes of the clip, as `in_resolve_at`.
ALTER TABLE project_files ADD COLUMN proxy_clip_at INTEGER;
ALTER TABLE project_files ADD COLUMN proxy_replaced_at INTEGER;

-- How many clips of its timeline an export was rendered from proxies for.
-- NULL: none, or nobody looked.
ALTER TABLE project_file_revisions ADD COLUMN on_proxies INTEGER;
