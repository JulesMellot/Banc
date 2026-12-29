-- The timeline an export was rendered from, when Banc saw the render (section
-- 9 of the plan). Its author and its date are those of the revision.
ALTER TABLE project_file_revisions ADD COLUMN timeline TEXT;
