-- The names of the folders of a project, for good: see `banc_proto::folders`.
ALTER TABLE projects ADD COLUMN layout TEXT NOT NULL DEFAULT 'classic'
    CHECK (layout IN ('classic', 'numbered'));

-- Whether the Banc of a machine knows the numbered folders, as it said when it
-- last connected. The others are never shown such a project.
ALTER TABLE machines ADD COLUMN numbered_folders INTEGER NOT NULL DEFAULT 0
    CHECK (numbered_folders IN (0, 1));
