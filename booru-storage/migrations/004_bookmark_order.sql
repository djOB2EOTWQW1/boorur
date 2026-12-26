CREATE TABLE bookmark_added (
    serial INTEGER PRIMARY KEY AUTOINCREMENT,
    site TEXT NOT NULL,
    number BLOB NOT NULL,
    UNIQUE(site, number),
    FOREIGN KEY(site,number) REFERENCES bookmark_posts ON DELETE CASCADE
) STRICT;
INSERT INTO bookmark_added(site,number)
SELECT site,number FROM bookmark_posts ORDER BY position,site,number;
CREATE TRIGGER bookmark_first_insert AFTER INSERT ON bookmark_posts
BEGIN
    INSERT INTO bookmark_added(site,number) VALUES(NEW.site, NEW.number);
END;
