-- History, restoration and retired files (section 5 of the plan). A retired
-- file keeps its revisions and its content: it is only no longer given to
-- the workstations.
ALTER TABLE project_files ADD COLUMN retired_at INTEGER;

-- The revision whose content a restoration brought back.
ALTER TABLE project_file_revisions ADD COLUMN restored_from INTEGER;

-- What people read instead of the name. The name stays: it is the folder of
-- the project on every workstation, and the paths of Resolve contain it.
ALTER TABLE projects ADD COLUMN title TEXT;
ALTER TABLE projects ADD COLUMN title_key TEXT;
CREATE UNIQUE INDEX projects_title ON projects (title_key);
