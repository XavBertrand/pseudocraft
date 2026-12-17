use anonym_core::txt::{DictionarySnapshot, TxtSession};
use rusqlite::{Connection, ErrorCode, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
#[cfg(any(windows, test))]
use std::{path::Path, time::Duration};
use zeroize::Zeroizing;

#[cfg(all(windows, feature = "neural-replay"))]
pub(crate) mod experimental_capture;
#[cfg(windows)]
mod windows;

pub const STORAGE_SCHEMA_VERSION: i64 = 4;

pub(crate) mod exports;
#[cfg(any(windows, test))]
const APPLICATION_ID: i64 = 0x5053_4352;
const ENVELOPE_VERSION: u32 = 1;
// Bump when allocation or restoration semantics change.
const DICTIONARY_ENGINE_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreError {
    ProtectionUnavailable,
    ProtectionFailed,
    DecryptionFailed,
    Integrity,
    UnsupportedSchema,
    UnsupportedPayload,
    Storage,
    Busy,
    Conflict,
    CaseNotFound,
    RevisionNotFound,
    InvalidName,
    LocalEnvironment,
    ExportPending,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Self::Busy,
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Self::Integrity,
            _ => Self::Storage,
        }
    }
}

pub struct Store {
    connection: Connection,
    protector: Box<dyn Protector>,
    #[cfg(any(windows, all(test, target_os = "linux")))]
    export_lock: std::path::PathBuf,
}

trait Protector: Send {
    fn protect(&self, bytes: &[u8]) -> Result<Vec<u8>, StoreError>;
    fn unprotect(&self, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError>;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    pub id: String,
    pub active_revision: String,
    #[serde(flatten)]
    pub details: CaseDetails,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaseDetails {
    pub name: String,
    pub created_at: i64,
    pub modified_at: i64,
    pub last_used_at: i64,
}

pub struct LoadedCase {
    pub case: Case,
    pub revision: Revision,
}

pub struct Revision {
    pub id: String,
    pub previous: Option<String>,
    pub created_at: i64,
    pub dictionary: TxtSession,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RevisionPayload {
    engine_version: u32,
    created_at: i64,
    previous: Option<String>,
    digest: [u8; 32],
    snapshot: DictionarySnapshot,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Envelope<T> {
    version: u32,
    kind: String,
    case_id: String,
    subject: String,
    payload: T,
}

impl Store {
    /// Production storage under the current Windows user's LocalAppData.
    #[cfg(windows)]
    pub fn open_local() -> Result<Self, StoreError> {
        let probe = b"PseudoCraft DPAPI";
        let protected = windows::Dpapi
            .protect(probe)
            .map_err(|_| StoreError::ProtectionUnavailable)?;
        if windows::Dpapi
            .unprotect(&protected)
            .as_deref()
            .map(Vec::as_slice)
            != Ok(probe.as_slice())
        {
            return Err(StoreError::ProtectionUnavailable);
        }
        let local = dirs::data_local_dir().ok_or(StoreError::LocalEnvironment)?;
        crate::files::validate_local(&local, false).map_err(|_| StoreError::LocalEnvironment)?;
        let directory = local
            .join("PseudoCraft")
            .join(if cfg!(feature = "s2-storage") {
                "Cases-S2-Experimental"
            } else {
                "Cases"
            });
        windows::prepare_directory(&local, &directory)?;
        Self::open_durable(&directory.join("cases.sqlite3"))
    }

    #[cfg(not(windows))]
    pub fn open_local() -> Result<Self, StoreError> {
        Err(StoreError::ProtectionUnavailable)
    }

    /// Native DPAPI with a caller-owned, isolated path for qualification.
    #[cfg(all(windows, any(test, feature = "native-test-support")))]
    pub fn open_test_native(path: &Path) -> Result<Self, StoreError> {
        Self::open_durable(path)
    }

    #[cfg(windows)]
    fn open_durable(path: &Path) -> Result<Self, StoreError> {
        let store = Self::open_with(path, Box::new(windows::Dpapi))?;
        // WAL synchronizes each commit without a rollback-journal unlink on the Windows VFS.
        let mode: String =
            store
                .connection
                .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Storage);
        }
        Ok(store)
    }

    #[cfg(any(windows, test))]
    fn open_with(path: &Path, protector: Box<dyn Protector>) -> Result<Self, StoreError> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(3))?;
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA recursive_triggers = ON;
             PRAGMA trusted_schema = OFF;
             PRAGMA temp_store = MEMORY;
             PRAGMA synchronous = EXTRA;
             PRAGMA secure_delete = ON;",
        )?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let application: i64 = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
        match (application, version) {
            (APPLICATION_ID, 1 | 2 | 3 | STORAGE_SCHEMA_VERSION) => {}
            (0, 0) => {
                let schema_count: i64 =
                    tx.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?;
                if schema_count != 0 {
                    return Err(StoreError::UnsupportedSchema);
                }
                tx.execute_batch(include_str!("storage.sql"))?;
                tx.pragma_update(None, "application_id", APPLICATION_ID)?;
            }
            _ => return Err(StoreError::UnsupportedSchema),
        }
        if version < 2 {
            tx.execute_batch(include_str!("storage-v2.sql"))?;
        }
        if version < 3 {
            tx.execute_batch(include_str!("storage-v3.sql"))?;
        }
        if version < STORAGE_SCHEMA_VERSION {
            tx.execute_batch(include_str!("storage-v4.sql"))?;
            tx.pragma_update(None, "user_version", STORAGE_SCHEMA_VERSION)?;
        }
        tx.commit()?;
        Ok(Self {
            connection,
            protector,
            #[cfg(any(windows, all(test, target_os = "linux")))]
            export_lock: path.with_extension("exports-lock"),
        })
    }

    pub fn create_case(&mut self, name: &str) -> Result<Case, StoreError> {
        let name = case_name(name)?;
        let id = random_id()?;
        let active_revision = random_id()?;
        let created_at = now()?;
        let details = CaseDetails {
            name,
            created_at,
            modified_at: created_at,
            last_used_at: created_at,
        };
        let dictionary = TxtSession::new().map_err(|_| StoreError::LocalEnvironment)?;
        let record = seal(&*self.protector, "case", &id, &active_revision, &details)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO cases VALUES (?1, ?2, ?3)",
            params![id, active_revision, record],
        )?;
        insert_revision(
            &tx,
            &*self.protector,
            &id,
            &active_revision,
            None,
            &dictionary,
            created_at,
        )?;
        tx.commit()?;
        Ok(Case {
            id,
            active_revision,
            details,
        })
    }

    pub fn list_cases(&self) -> Result<Vec<Case>, StoreError> {
        let mut query = self
            .connection
            .prepare("SELECT id, active_revision, protected FROM cases")?;
        let mut rows = query.query([])?;
        let mut cases = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let active_revision: String = row.get(1)?;
            let record: Vec<u8> = row.get(2)?;
            let details = decode_case(&*self.protector, &id, &active_revision, &record)?;
            cases.push(Case {
                id,
                active_revision,
                details,
            });
        }
        cases.sort_unstable_by(|a, b| {
            b.details
                .last_used_at
                .cmp(&a.details.last_used_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(cases)
    }

    pub fn case(&self, id: &str) -> Result<Case, StoreError> {
        read_case(&self.connection, &*self.protector, id)
    }

    pub fn open_case(&mut self, id: &str) -> Result<LoadedCase, StoreError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut case = read_case(&tx, &*self.protector, id)?;
        let revision = read_revision(&tx, &*self.protector, id, &case.active_revision)?;
        case.details.last_used_at = now()?.max(case.details.last_used_at);
        update_case(&tx, &*self.protector, &case)?;
        tx.commit()?;
        Ok(LoadedCase { case, revision })
    }

    pub fn rename_case(&mut self, id: &str, name: &str) -> Result<(), StoreError> {
        let name = case_name(name)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut case = read_case(&tx, &*self.protector, id)?;
        case.details.name = name;
        case.details.modified_at = now()?.max(case.details.modified_at);
        update_case(&tx, &*self.protector, &case)?;
        tx.commit()?;
        Ok(())
    }

    /// The caller must obtain explicit confirmation and explain the loss of restoration.
    pub fn delete_case(&mut self, id: &str) -> Result<(), StoreError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        read_case(&tx, &*self.protector, id)?;
        exports::guard_case_deletion(&tx, &*self.protector, id)?;
        tx.execute("DELETE FROM cases WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn revision(&self, case_id: &str, id: &str) -> Result<Revision, StoreError> {
        read_revision(&self.connection, &*self.protector, case_id, id)
    }

    /// Advance only from the expected head and retain all previously emitted assignments.
    pub fn commit_dictionary(
        &mut self,
        case_id: &str,
        expected: &str,
        dictionary: &TxtSession,
    ) -> Result<String, StoreError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = advance_dictionary(&tx, &*self.protector, case_id, expected, dictionary)?;
        tx.commit()?;
        Ok(id)
    }
}

fn advance_dictionary(
    connection: &Connection,
    protector: &dyn Protector,
    case_id: &str,
    expected: &str,
    dictionary: &TxtSession,
) -> Result<String, StoreError> {
    let mut case = read_case(connection, protector, case_id)?;
    if case.active_revision != expected {
        return Err(StoreError::Conflict);
    }
    if exports::case_has_active_export(connection, case_id)? {
        return Err(StoreError::ExportPending);
    }
    let prior = read_revision(connection, protector, case_id, expected)?;
    if !dictionary.preserves(&prior.dictionary) {
        return Err(StoreError::Integrity);
    }
    if prior.dictionary.preserves(dictionary) {
        return Ok(case.active_revision);
    }
    let created_at = now()?
        .max(case.details.modified_at)
        .max(case.details.last_used_at);
    let id = random_id()?;
    insert_revision(
        connection,
        protector,
        case_id,
        &id,
        Some(expected),
        dictionary,
        created_at,
    )?;
    case.active_revision.clone_from(&id);
    case.details.modified_at = created_at;
    case.details.last_used_at = created_at;
    update_case(connection, protector, &case)?;
    Ok(id)
}

fn now() -> Result<i64, StoreError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| duration.as_millis().try_into().ok())
        .ok_or(StoreError::LocalEnvironment)
}

fn random_id() -> Result<String, StoreError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| StoreError::LocalEnvironment)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

fn case_name(name: &str) -> Result<String, StoreError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 || name.chars().any(char::is_control) {
        return Err(StoreError::InvalidName);
    }
    Ok(name.to_owned())
}

fn read_case(
    connection: &Connection,
    protector: &dyn Protector,
    id: &str,
) -> Result<Case, StoreError> {
    let (active_revision, record): (String, Vec<u8>) = connection
        .query_row(
            "SELECT active_revision, protected FROM cases WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or(StoreError::CaseNotFound)?;
    let details = decode_case(protector, id, &active_revision, &record)?;
    Ok(Case {
        id: id.into(),
        active_revision,
        details,
    })
}

fn decode_case(
    protector: &dyn Protector,
    id: &str,
    revision: &str,
    record: &[u8],
) -> Result<CaseDetails, StoreError> {
    let details: CaseDetails = unseal(protector, "case", id, revision, record)?;
    if details.created_at < 0
        || details.modified_at < details.created_at
        || details.last_used_at < details.created_at
        || case_name(&details.name).as_deref() != Ok(details.name.as_str())
    {
        return Err(StoreError::Integrity);
    }
    Ok(details)
}

fn update_case(
    connection: &Connection,
    protector: &dyn Protector,
    case: &Case,
) -> Result<(), StoreError> {
    let record = seal(
        protector,
        "case",
        &case.id,
        &case.active_revision,
        &case.details,
    )?;
    connection.execute(
        "UPDATE cases SET active_revision = ?1, protected = ?2 WHERE id = ?3",
        params![case.active_revision, record, case.id],
    )?;
    Ok(())
}

fn insert_revision(
    connection: &Connection,
    protector: &dyn Protector,
    case_id: &str,
    id: &str,
    previous: Option<&str>,
    dictionary: &TxtSession,
    created_at: i64,
) -> Result<(), StoreError> {
    let snapshot = dictionary.snapshot();
    let digest = snapshot_digest(&snapshot)?;
    // Refuse to commit a revision that the current reader cannot reconstruct.
    let record = seal(
        protector,
        "dictionary",
        case_id,
        id,
        RevisionPayload {
            engine_version: DICTIONARY_ENGINE_VERSION,
            created_at,
            previous: previous.map(str::to_owned),
            snapshot,
            digest,
        },
    )?;
    decode_revision(protector, case_id, id, previous, &record)?;
    connection.execute(
        "INSERT INTO revisions VALUES (?1, ?2, ?3, ?4)",
        params![case_id, id, previous, record],
    )?;
    Ok(())
}

fn read_revision(
    connection: &Connection,
    protector: &dyn Protector,
    case_id: &str,
    id: &str,
) -> Result<Revision, StoreError> {
    let (previous, record): (Option<String>, Vec<u8>) = connection
        .query_row(
            "SELECT previous, protected FROM revisions WHERE case_id = ?1 AND id = ?2",
            params![case_id, id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or(StoreError::RevisionNotFound)?;
    decode_revision(protector, case_id, id, previous.as_deref(), &record)
}

fn decode_revision(
    protector: &dyn Protector,
    case_id: &str,
    id: &str,
    expected_previous: Option<&str>,
    record: &[u8],
) -> Result<Revision, StoreError> {
    let payload: RevisionPayload = unseal(protector, "dictionary", case_id, id, record)?;
    if payload.engine_version != DICTIONARY_ENGINE_VERSION {
        return Err(StoreError::UnsupportedPayload);
    }
    if payload.previous.as_deref() != expected_previous
        || snapshot_digest(&payload.snapshot)? != payload.digest
    {
        return Err(StoreError::Integrity);
    }
    let dictionary = TxtSession::from_snapshot(payload.snapshot).map_err(|error| match error {
        anonym_core::txt::TxtError::UnsupportedDictionaryVersion => StoreError::UnsupportedPayload,
        _ => StoreError::Integrity,
    })?;
    Ok(Revision {
        id: id.into(),
        previous: payload.previous,
        created_at: payload.created_at,
        dictionary,
    })
}

fn serialize(payload: &impl Serialize) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    let mut bytes = Zeroizing::new(Vec::new());
    serde_json::to_writer(&mut *bytes, payload).map_err(|_| StoreError::Integrity)?;
    Ok(bytes)
}

fn snapshot_digest(snapshot: &DictionarySnapshot) -> Result<[u8; 32], StoreError> {
    Ok(Sha256::digest(serialize(snapshot)?.as_slice()).into())
}

fn seal(
    protector: &dyn Protector,
    kind: &str,
    case_id: &str,
    subject: &str,
    payload: impl Serialize,
) -> Result<Vec<u8>, StoreError> {
    let bytes = serialize(&Envelope {
        version: ENVELOPE_VERSION,
        kind: kind.into(),
        case_id: case_id.into(),
        subject: subject.into(),
        payload,
    })?;
    protector.protect(&bytes)
}

fn unseal<T: DeserializeOwned>(
    protector: &dyn Protector,
    kind: &str,
    case_id: &str,
    subject: &str,
    record: &[u8],
) -> Result<T, StoreError> {
    let bytes = protector.unprotect(record)?;
    let envelope: Envelope<T> =
        serde_json::from_slice(&bytes).map_err(|_| StoreError::Integrity)?;
    if envelope.version != ENVELOPE_VERSION {
        return Err(StoreError::UnsupportedPayload);
    }
    if envelope.case_id != case_id || envelope.kind != kind || envelope.subject != subject {
        return Err(StoreError::Integrity);
    }
    Ok(envelope.payload)
}

#[cfg(test)]
mod tests;
