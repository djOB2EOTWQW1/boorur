-- Schema 5 stored the same value for the old default and an explicit opt-out.
-- Apply the new default once so existing folder rules also save without asking.
UPDATE bookmark_folders SET auto_add = 1 WHERE auto_add = 0;
