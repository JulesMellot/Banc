-- What a render lacked: a JSON list of names, only ever shown.
ALTER TABLE render_jobs ADD COLUMN missing TEXT;
