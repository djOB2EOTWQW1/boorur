ALTER TABLE bookmark_folders ADD COLUMN auto_add INTEGER NOT NULL DEFAULT 0 CHECK (auto_add IN (0, 1));
