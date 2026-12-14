CREATE TABLE posts (
    site TEXT NOT NULL,
    number BLOB NOT NULL CHECK (length(number) = 8),
    rating TEXT NOT NULL CHECK (rating IN ('safe', 'general', 'sensitive', 'questionable', 'explicit')),
    preview_url TEXT,
    original_url TEXT,
    PRIMARY KEY (site, number)
) STRICT, WITHOUT ROWID;

CREATE TABLE post_tags (
    site TEXT NOT NULL,
    number BLOB NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    tag TEXT NOT NULL,
    PRIMARY KEY (site, number, position),
    FOREIGN KEY (site, number) REFERENCES posts (site, number) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
