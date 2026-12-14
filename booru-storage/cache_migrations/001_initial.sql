CREATE TABLE cache_entries (
    kind TEXT NOT NULL CHECK (kind IN ('thumbnail', 'named')),
    namespace TEXT NOT NULL,
    entry_key TEXT NOT NULL,
    preview_url TEXT,
    expires_at_ns INTEGER NOT NULL,
    last_used INTEGER NOT NULL,
    value BLOB NOT NULL,
    value_bytes INTEGER GENERATED ALWAYS AS (length(value)) STORED,
    PRIMARY KEY (kind, namespace, entry_key),
    CHECK ((kind = 'thumbnail') = (preview_url IS NOT NULL))
) STRICT;

CREATE INDEX cache_expiration ON cache_entries(expires_at_ns);
CREATE INDEX cache_lru ON cache_entries(last_used, value_bytes);
