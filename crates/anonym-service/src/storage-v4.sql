CREATE TABLE export_history_visibility (
    export_id TEXT PRIMARY KEY NOT NULL REFERENCES exports(id) ON DELETE CASCADE,
    protected BLOB NOT NULL CHECK (length(protected) <= 8192)
) STRICT;
