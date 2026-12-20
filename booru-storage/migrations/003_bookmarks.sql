CREATE TABLE bookmark_posts (
    site TEXT NOT NULL,
    number BLOB NOT NULL CHECK (length(number) = 8),
    position INTEGER NOT NULL,
    rating TEXT NOT NULL CHECK (rating IN ('safe', 'general', 'sensitive', 'questionable', 'explicit')),
    metadata TEXT NOT NULL,
    PRIMARY KEY (site, number)
) STRICT, WITHOUT ROWID;

CREATE INDEX bookmark_posts_order ON bookmark_posts(position);

CREATE TABLE bookmark_media (
    site TEXT NOT NULL,
    number BLOB NOT NULL,
    bytes BLOB NOT NULL CHECK (length(bytes) BETWEEN 1 AND 8388608),
    PRIMARY KEY (site, number),
    FOREIGN KEY (site, number) REFERENCES bookmark_posts ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE TABLE bookmark_folders (
    id TEXT PRIMARY KEY NOT NULL,
    parent TEXT REFERENCES bookmark_folders(id),
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    cover_site TEXT,
    cover_number BLOB,
    CHECK ((cover_site IS NULL) = (cover_number IS NULL)),
    FOREIGN KEY (cover_site, cover_number) REFERENCES bookmark_posts ON DELETE SET NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX bookmark_folder_order ON bookmark_folders(parent, position);

CREATE TABLE bookmark_members (
    folder TEXT NOT NULL REFERENCES bookmark_folders ON DELETE CASCADE,
    site TEXT NOT NULL,
    number BLOB NOT NULL,
    position INTEGER NOT NULL,
    PRIMARY KEY (folder, site, number),
    FOREIGN KEY (site, number) REFERENCES bookmark_posts ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE INDEX bookmark_members_by_post ON bookmark_members(site, number);
CREATE INDEX bookmark_members_order ON bookmark_members(folder, position);

CREATE TRIGGER bookmark_clear_removed_cover AFTER DELETE ON bookmark_members BEGIN
    UPDATE bookmark_folders SET cover_site = NULL, cover_number = NULL
    WHERE id = old.folder AND cover_site = old.site AND cover_number = old.number;
END;

CREATE TABLE bookmark_rules (
    folder TEXT NOT NULL REFERENCES bookmark_folders ON DELETE CASCADE,
    site TEXT NOT NULL,
    tag TEXT NOT NULL,
    PRIMARY KEY (folder, site, tag)
) STRICT, WITHOUT ROWID;
