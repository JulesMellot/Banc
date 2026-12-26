-- When the last workstation that had a content gave it up through a release,
-- which left it to the depots on purpose. A workstation that has it again
-- clears it. NULL also stands for "unknown": releases of before this column.
ALTER TABLE blobs ADD COLUMN offloaded_at INTEGER;
