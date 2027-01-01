CREATE TABLE local_media (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    site TEXT NOT NULL,
    number BLOB NOT NULL CHECK (length(number) = 8),
    path BLOB NOT NULL,
    name TEXT NOT NULL,
    size BLOB NOT NULL CHECK (length(size) = 8),
    identity BLOB NOT NULL,
    UNIQUE (path, identity),
    FOREIGN KEY (site, number) REFERENCES posts (site, number) ON DELETE CASCADE
) STRICT;
CREATE INDEX local_media_post ON local_media (site, number);
CREATE INDEX local_media_identity ON local_media (identity);
