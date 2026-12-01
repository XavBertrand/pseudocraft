CREATE TABLE cases (
    id TEXT NOT NULL PRIMARY KEY,
    active_revision TEXT NOT NULL,
    protected BLOB NOT NULL,
    FOREIGN KEY (id, active_revision) REFERENCES revisions(case_id, id)
        DEFERRABLE INITIALLY DEFERRED
) STRICT;

CREATE TABLE revisions (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    previous TEXT,
    protected BLOB NOT NULL,
    PRIMARY KEY (case_id, id),
    FOREIGN KEY (case_id, previous) REFERENCES revisions(case_id, id)
        DEFERRABLE INITIALLY DEFERRED
) STRICT;

CREATE UNIQUE INDEX one_successor ON revisions(case_id, previous) WHERE previous IS NOT NULL;
CREATE UNIQUE INDEX one_initial ON revisions(case_id) WHERE previous IS NULL;

CREATE TRIGGER immutable_revision BEFORE UPDATE ON revisions BEGIN
    SELECT RAISE(ABORT, 'immutable revision');
END;

CREATE TRIGGER retain_case_revisions BEFORE DELETE ON revisions
WHEN EXISTS (SELECT 1 FROM cases WHERE id = old.case_id) BEGIN
    SELECT RAISE(ABORT, 'retain case revisions');
END;
