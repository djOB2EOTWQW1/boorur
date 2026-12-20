-- NULL preserves absence in existing downloads. Use the same unsigned
-- big-endian representation as post numbers for full-range byte counts.
ALTER TABLE posts ADD COLUMN width INTEGER CHECK (width BETWEEN 0 AND 4294967295);
ALTER TABLE posts ADD COLUMN height INTEGER CHECK (height BETWEEN 0 AND 4294967295);
ALTER TABLE posts ADD COLUMN size_bytes BLOB CHECK (length(size_bytes) = 8);
ALTER TABLE posts ADD COLUMN format TEXT;
ALTER TABLE posts ADD COLUMN media_kind TEXT CHECK (media_kind IN ('image', 'animation', 'video'));
ALTER TABLE post_tags ADD COLUMN category TEXT;
