CREATE TABLE review_snapshots (
    export_id TEXT PRIMARY KEY NOT NULL REFERENCES exports(id) ON DELETE CASCADE,
    protected BLOB CHECK (length(protected) <= 67108864)
) STRICT;
