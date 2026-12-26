-- When the first comment came that nobody was told about. NULL: none waits.
ALTER TABLE review_links ADD COLUMN untold_since INTEGER;
