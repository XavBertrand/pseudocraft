CREATE TABLE documents (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL,
    revision_id TEXT NOT NULL,
    protected BLOB NOT NULL,
    FOREIGN KEY (case_id, revision_id) REFERENCES revisions(case_id, id) ON DELETE CASCADE
) STRICT;
CREATE INDEX documents_revision ON documents(case_id, revision_id);

CREATE TABLE exports (
    id TEXT PRIMARY KEY NOT NULL,
    document_id TEXT NOT NULL UNIQUE REFERENCES documents(id) ON DELETE CASCADE,
    state TEXT NOT NULL CHECK (state IN ('pending', 'ready', 'published', 'attention', 'aborted')),
    protected BLOB NOT NULL
) STRICT;
CREATE INDEX exports_recovery ON exports(state);

CREATE TRIGGER case_with_unresolved_export
BEFORE DELETE ON cases
WHEN EXISTS (
    SELECT 1 FROM documents d JOIN exports e ON e.document_id = d.id
    WHERE d.case_id = OLD.id AND e.state IN ('pending', 'ready', 'attention')
)
BEGIN
    SELECT RAISE(ABORT, 'unresolved export');
END;
