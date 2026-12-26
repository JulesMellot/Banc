-- The video of a link, straight from the depot to the browser.
-- Without a row, it is allowed.
CREATE TABLE review_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    direct INTEGER NOT NULL CHECK (direct IN (0, 1))
);

-- How the video went when the link was last watched.
ALTER TABLE review_links ADD COLUMN watched_direct INTEGER NOT NULL DEFAULT 0
    CHECK (watched_direct IN (0, 1));
