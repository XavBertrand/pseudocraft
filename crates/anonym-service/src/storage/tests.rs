use super::*;
use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::process,
};
use std::fs;

const NAME: &str = "C01-confidentiel-titre";
const ORIGINAL: &str = "C01-confidentiel-original@preuve.invalid";

pub(super) struct Fixture;

impl InferenceEngine for Fixture {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(vec![])
    }
}

// Deterministic test envelope with corruption detection. Only compiled in this test module.
pub(super) struct TestProtector;

impl Protector for TestProtector {
    fn protect(&self, bytes: &[u8]) -> Result<Vec<u8>, StoreError> {
        let mut output = Sha256::digest(bytes).to_vec();
        output.extend(bytes.iter().map(|byte| byte ^ 0xa5));
        Ok(output)
    }

    fn unprotect(&self, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let (digest, transformed) = bytes
            .split_at_checked(32)
            .ok_or(StoreError::DecryptionFailed)?;
        let plain = Zeroizing::new(
            transformed
                .iter()
                .map(|byte| byte ^ 0xa5)
                .collect::<Vec<_>>(),
        );
        if &Sha256::digest(&plain[..])[..] != digest {
            return Err(StoreError::DecryptionFailed);
        }
        Ok(plain)
    }
}

pub(super) fn open(path: &Path) -> Store {
    Store::open_with(path, Box::new(TestProtector)).unwrap()
}

fn dictionary_flow(store: &mut Store) -> (String, String, Vec<u8>) {
    let case = store.create_case(NAME).unwrap();
    let mut loaded = store.open_case(&case.id).unwrap();
    let output = process(
        ORIGINAL.as_bytes(),
        &mut Fixture,
        &mut loaded.revision.dictionary,
    )
    .unwrap();
    let revision = store
        .commit_dictionary(&case.id, &case.active_revision, &loaded.revision.dictionary)
        .unwrap();
    assert_ne!(revision, case.active_revision);
    (case.id, revision, output.bytes)
}

#[test]
fn reopen_extend_restore_history_and_keep_cases_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cases.db");
    let (id, historical, output) = dictionary_flow(&mut open(&path));
    let output = std::str::from_utf8(&output).unwrap();
    let mut store = open(&path);
    let mut loaded = store.open_case(&id).unwrap();
    assert_eq!(loaded.case.details.name, NAME);
    assert_eq!(loaded.revision.id, historical);
    assert_eq!(
        loaded.revision.dictionary.restore(output).plain_text,
        ORIGINAL
    );
    let repeated = process(
        ORIGINAL.as_bytes(),
        &mut Fixture,
        &mut loaded.revision.dictionary,
    )
    .unwrap();
    assert_eq!(repeated.bytes, output.as_bytes());
    assert_eq!(
        store
            .commit_dictionary(&id, &historical, &loaded.revision.dictionary)
            .unwrap(),
        historical
    );

    let second = store.create_case("Autre dossier synthétique").unwrap();
    let other = store.open_case(&second.id).unwrap();
    assert_eq!(other.revision.dictionary.restore(output).restored_count, 0);
    assert!(matches!(
        store.revision(&second.id, &historical),
        Err(StoreError::RevisionNotFound)
    ));
    assert!(matches!(
        store.commit_dictionary(&id, &historical, &other.revision.dictionary),
        Err(StoreError::Integrity)
    ));

    let mut concurrent = open(&path);
    let stale = concurrent.open_case(&id).unwrap();
    let input = format!("{ORIGINAL}, contact additionnel@preuve.invalid");
    let next_output = process(
        input.as_bytes(),
        &mut Fixture,
        &mut loaded.revision.dictionary,
    )
    .unwrap();
    let new_id = store
        .commit_dictionary(&id, &historical, &loaded.revision.dictionary)
        .unwrap();
    let next_output = std::str::from_utf8(&next_output.bytes).unwrap();
    assert!(next_output.starts_with(output));
    assert_ne!(new_id, historical);
    assert!(matches!(
        concurrent.commit_dictionary(&id, &historical, &stale.revision.dictionary),
        Err(StoreError::Conflict)
    ));

    store
        .rename_case(&id, "Affaire synthétique renommée")
        .unwrap();
    drop(store);
    let mut store = open(&path);
    let loaded = store.open_case(&id).unwrap();
    assert_eq!(loaded.case.details.name, "Affaire synthétique renommée");
    assert_eq!(
        loaded.revision.previous.as_deref(),
        Some(historical.as_str())
    );
    assert_eq!(
        loaded.revision.dictionary.restore(next_output).plain_text,
        input
    );
    let old = store.revision(&id, &historical).unwrap();
    assert_eq!(old.dictionary.restore(output).plain_text, ORIGINAL);
    assert_eq!(old.dictionary.restore(next_output).restored_count, 1);
    assert!(
        store
            .connection
            .execute(
                "UPDATE revisions SET previous = NULL WHERE id = ?1",
                [&new_id]
            )
            .is_err()
    );
    assert!(
        store
            .connection
            .execute("DELETE FROM revisions WHERE id = ?1", [&new_id])
            .is_err()
    );
    assert!(
        store
            .connection
            .execute(
                "INSERT OR REPLACE INTO revisions
                 SELECT case_id, id, previous, X'01' FROM revisions WHERE id = ?1",
                [&new_id],
            )
            .is_err()
    );

    store.delete_case(&id).unwrap();
    assert!(matches!(
        store.open_case(&id),
        Err(StoreError::CaseNotFound)
    ));
    assert!(matches!(
        store.revision(&id, &historical),
        Err(StoreError::RevisionNotFound)
    ));
    assert_eq!(store.list_cases().unwrap().len(), 1);
    assert_eq!(store.list_cases().unwrap()[0].id, second.id);
}

#[test]
fn no_plaintext_in_sqlite_main_database_wal_shm_or_rollback_journal() {
    for mode in ["DELETE", "WAL"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cases.db");
        #[cfg(windows)]
        let mut store = Store::open_test_native(&path).unwrap();
        #[cfg(not(windows))]
        let mut store = open(&path);
        store
            .connection
            .pragma_update(None, "journal_mode", mode)
            .unwrap();
        let (id, _, _) = dictionary_flow(&mut store);
        let mut tx = store.connection.transaction().unwrap();
        tx.execute("DELETE FROM cases WHERE id = ?1", [&id])
            .unwrap();
        let files = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        let has_file = |suffix: &str| {
            files
                .iter()
                .any(|file| file.to_string_lossy().ends_with(suffix))
        };
        if mode == "WAL" {
            assert!(has_file("-wal") && has_file("-shm"));
        } else {
            assert!(has_file("-journal"));
        }
        for file in files {
            let bytes = read_sqlite_file(&file);
            for marker in [NAME, ORIGINAL] {
                assert!(
                    !bytes
                        .windows(marker.len())
                        .any(|window| window == marker.as_bytes())
                );
            }
        }
        tx.set_drop_behavior(rusqlite::DropBehavior::Rollback);
        drop(tx);
        drop(store);
        #[cfg(windows)]
        let mut reopened = Store::open_test_native(&path).unwrap();
        #[cfg(not(windows))]
        let mut reopened = open(&path);
        assert!(reopened.open_case(&id).is_ok());
    }
}

#[cfg(not(windows))]
pub(super) fn read_sqlite_file(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap()
}

#[cfg(windows)]
pub(super) fn read_sqlite_file(path: &Path) -> Vec<u8> {
    use std::{os::windows::io::AsRawHandle, ptr::null, slice};
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile,
        },
    };
    let file = fs::File::open(path).unwrap();
    let size = file.metadata().unwrap().len().try_into().unwrap();
    if size == 0 {
        return vec![];
    }
    // SQLite keeps mandatory byte-range locks in the SHM file on Windows.
    // A read-only mapping permits inspection while the transaction keeps the files alive.
    unsafe {
        let mapping = CreateFileMappingW(file.as_raw_handle(), null(), PAGE_READONLY, 0, 0, null());
        assert!(!mapping.is_null(), "{}", std::io::Error::last_os_error());
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, size);
        CloseHandle(mapping);
        assert!(!view.Value.is_null(), "{}", std::io::Error::last_os_error());
        let bytes = slice::from_raw_parts(view.Value.cast::<u8>(), size).to_vec();
        UnmapViewOfFile(view);
        bytes
    }
}

#[test]
fn refuses_unknown_schemas_or_preexisting_databases_without_mutating_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cases.db");
    let mut store = open(&path);
    let case = store.create_case(NAME).unwrap();
    store
        .connection
        .pragma_update(None, "user_version", STORAGE_SCHEMA_VERSION + 1)
        .unwrap();
    drop(store);
    let before = fs::read(&path).unwrap();
    assert!(matches!(
        Store::open_with(&path, Box::new(TestProtector)),
        Err(StoreError::UnsupportedSchema)
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    let connection = Connection::open(&path).unwrap();
    connection
        .pragma_update(None, "user_version", STORAGE_SCHEMA_VERSION)
        .unwrap();
    assert!(open(&path).open_case(&case.id).is_ok());

    let unrelated = dir.path().join("unrelated.db");
    Connection::open(&unrelated)
        .unwrap()
        .execute("CREATE TABLE business (name TEXT)", [])
        .unwrap();
    assert!(matches!(
        Store::open_with(&unrelated, Box::new(TestProtector)),
        Err(StoreError::UnsupportedSchema)
    ));
}

#[test]
fn rejects_corruption_and_ciphertext_swaps() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir.path().join("cases.db"));
    let (id, revision, _) = dictionary_flow(&mut store);
    let other = store.create_case("Autre").unwrap();
    let record: Vec<u8> = store
        .connection
        .query_row(
            "SELECT protected FROM revisions WHERE id = ?1",
            [&other.active_revision],
            |row| row.get(0),
        )
        .unwrap();
    store
        .connection
        .execute_batch("DROP TRIGGER immutable_revision;")
        .unwrap();
    store
        .connection
        .execute(
            "UPDATE revisions SET protected = ?1 WHERE id = ?2",
            params![record, revision],
        )
        .unwrap();
    assert!(matches!(store.open_case(&id), Err(StoreError::Integrity)));
    store
        .connection
        .execute(
            "UPDATE revisions SET protected = X'ABCDEF' WHERE id = ?1",
            [&revision],
        )
        .unwrap();
    assert!(matches!(
        store.open_case(&id),
        Err(StoreError::DecryptionFailed)
    ));
}

#[test]
fn protection_failure_rolls_back_folder_creation_and_revision_commit() {
    struct FailsAfter {
        remaining: std::cell::Cell<usize>,
    }

    impl Protector for FailsAfter {
        fn protect(&self, bytes: &[u8]) -> Result<Vec<u8>, StoreError> {
            let remaining = self.remaining.get();
            if remaining == 0 {
                return Err(StoreError::ProtectionFailed);
            }
            self.remaining.set(remaining - 1);
            TestProtector.protect(bytes)
        }

        fn unprotect(&self, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError> {
            TestProtector.unprotect(bytes)
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cases.db");
    let failing = || {
        Box::new(FailsAfter {
            remaining: std::cell::Cell::new(1),
        })
    };
    let mut store = Store::open_with(&path, failing()).unwrap();
    assert!(matches!(
        store.create_case(NAME),
        Err(StoreError::ProtectionFailed)
    ));
    assert!(store.list_cases().unwrap().is_empty());

    let case = open(&path).create_case(NAME).unwrap();
    let mut store = Store::open_with(&path, failing()).unwrap();
    let mut prior = store.revision(&case.id, &case.active_revision).unwrap();
    process(ORIGINAL.as_bytes(), &mut Fixture, &mut prior.dictionary).unwrap();
    assert!(matches!(
        store.commit_dictionary(&case.id, &case.active_revision, &prior.dictionary),
        Err(StoreError::ProtectionFailed)
    ));
    drop(store);
    let mut verified = open(&path);
    let loaded = verified.open_case(&case.id).unwrap();
    assert_eq!(loaded.revision.id, case.active_revision);
    assert_eq!(loaded.revision.dictionary.mappings().count(), 0);
    let revisions: i64 = verified
        .connection
        .query_row("SELECT count(*) FROM revisions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(revisions, 1);
}

#[cfg(not(windows))]
#[test]
fn production_without_dpapi_fails_closed() {
    assert!(matches!(
        Store::open_local(),
        Err(StoreError::ProtectionUnavailable)
    ));
}

#[cfg(windows)]
#[test]
fn dpapi_reopens_in_a_new_process() {
    const CHILD: &str = "PSEUDOCRAFT_C01_NATIVE_TEST_DIR";
    if let Some(directory) = std::env::var_os(CHILD) {
        let directory = std::path::PathBuf::from(directory);
        let mut store = Store::open_test_native(&directory.join("cases.db")).unwrap();
        let case = store.list_cases().unwrap().pop().unwrap();
        let loaded = store.open_case(&case.id).unwrap();
        let bytes = fs::read(directory.join("fixture.anon.txt")).unwrap();
        assert_eq!(
            loaded
                .revision
                .dictionary
                .restore(std::str::from_utf8(&bytes).unwrap())
                .plain_text,
            ORIGINAL
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cases.db");
    let (id, historical, output) = dictionary_flow(&mut Store::open_test_native(&path).unwrap());
    fs::write(dir.path().join("fixture.anon.txt"), &output).unwrap();
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "storage::tests::dpapi_reopens_in_a_new_process"])
        .env(CHILD, dir.path())
        .status()
        .unwrap();
    assert!(result.success());

    let mut store = Store::open_test_native(&path).unwrap();
    store
        .connection
        .execute_batch("DROP TRIGGER immutable_revision;")
        .unwrap();
    store
        .connection
        .execute(
            "UPDATE revisions SET protected = X'020304' WHERE id = ?1",
            [&historical],
        )
        .unwrap();
    assert!(matches!(
        store.open_case(&id),
        Err(StoreError::DecryptionFailed)
    ));
    let bytes = fs::read(path).unwrap();
    for marker in [NAME, ORIGINAL] {
        assert!(
            !bytes
                .windows(marker.len())
                .any(|window| window == marker.as_bytes())
        );
    }
}

#[test]
fn sqlite_recovers_after_a_process_exits_inside_a_write_transaction() {
    const CHILD: &str = "PSEUDOCRAFT_C01_ROLLBACK_TEST_DB";
    if let Some(path) = std::env::var_os(CHILD) {
        let path = std::path::PathBuf::from(path);
        let mut store = open(&path);
        let tx = store.connection.transaction().unwrap();
        tx.execute("DELETE FROM cases", []).unwrap();
        assert!(path.with_file_name("cases.db-journal").is_file());
        std::process::exit(19);
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cases.db");
    let (id, historical, output) = dictionary_flow(&mut open(&path));
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "storage::tests::sqlite_recovers_after_a_process_exits_inside_a_write_transaction",
        ])
        .env(CHILD, &path)
        .status()
        .unwrap();
    assert_eq!(result.code(), Some(19));
    assert!(path.with_file_name("cases.db-journal").is_file());
    for _ in 0..2 {
        let loaded = open(&path).open_case(&id).unwrap();
        assert_eq!(loaded.revision.id, historical);
        assert_eq!(
            loaded
                .revision
                .dictionary
                .restore(std::str::from_utf8(&output).unwrap())
                .plain_text,
            ORIGINAL
        );
    }
}

#[test]
#[ignore = "synthetic release benchmark, run explicitly with --release --ignored --nocapture"]
fn benchmark_storage() {
    use std::{hint::black_box, time::Instant};

    for count in [100, 1_000, 5_000] {
        let text = (0..count)
            .map(|index| format!("contact{index:05}@synthetique.invalid\n"))
            .collect::<String>();
        let mut samples = [[0; 5]; 4];
        let mut database_bytes = 0;
        let [creates, commits, loads, restores] = &mut samples;
        for (((create_sample, commit_sample), load_sample), restore_sample) in creates
            .iter_mut()
            .zip(commits.iter_mut())
            .zip(loads.iter_mut())
            .zip(restores.iter_mut())
        {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("cases.db");
            #[cfg(windows)]
            let mut store = Store::open_test_native(&path).unwrap();
            #[cfg(not(windows))]
            let mut store = open(&path);

            let start = Instant::now();
            let case = store.create_case(NAME).unwrap();
            *create_sample = start.elapsed().as_micros();

            let mut revision = store.revision(&case.id, &case.active_revision).unwrap();
            let output = process(text.as_bytes(), &mut Fixture, &mut revision.dictionary).unwrap();
            assert_eq!(output.substitution_count, count);

            let start = Instant::now();
            store
                .commit_dictionary(&case.id, &case.active_revision, &revision.dictionary)
                .unwrap();
            *commit_sample = start.elapsed().as_micros();
            database_bytes = fs::metadata(&path).unwrap().len();
            drop(revision);
            drop(store);

            #[cfg(windows)]
            let mut store = Store::open_test_native(&path).unwrap();
            #[cfg(not(windows))]
            let mut store = open(&path);

            let start = Instant::now();
            let loaded = store.open_case(&case.id).unwrap();
            *load_sample = start.elapsed().as_micros();

            let output = std::str::from_utf8(&output.bytes).unwrap();
            let response = output.lines().take(10).collect::<Vec<_>>().join("\n");
            let start = Instant::now();
            let result = black_box(loaded.revision.dictionary.restore(&response));
            *restore_sample = start.elapsed().as_micros();
            assert_eq!(result.restored_count, 10);
        }
        let [create, commit, load, restore] = samples.map(|mut samples| {
            samples.sort_unstable();
            samples[2]
        });
        println!(
            "mappings={count} create_us={create} commit_us={commit} load_us={load} restore_us={restore} sqlite_bytes={database_bytes}"
        );
    }
}

#[test]
fn legacy_multiline_dictionary_remains_reversible_after_additive_revision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cases.db");
    let (case, historical, artifact) = dictionary_flow(&mut open(&path));
    let mut store = open(&path);
    let mut loaded = store.open_case(&case).unwrap();
    let source = "Grand\r\n\tBois";
    let mut report = anonym_core::txt::detect(source.as_bytes(), &mut Fixture).unwrap();
    report.entities.push(anonym_core::txt::Detection::manual(
        anonym_core::txt::ByteSpan {
            start: 0,
            end: source.len(),
        },
        anonym_core::txt::Category::Location,
    ));
    let output = loaded
        .revision
        .dictionary
        .rewrite(source.as_bytes(), report)
        .unwrap();
    let emitted = std::str::from_utf8(&output.bytes).unwrap();

    // Simulate the protected envelope written by M4E.2B, before the version bump.
    let mut json = serde_json::to_value(loaded.revision.dictionary.snapshot()).unwrap();
    let legacy = random_id().unwrap();
    for version in [1, 99] {
        json["version"] = version.into();
        let snapshot = serde_json::from_value(json.clone()).unwrap();
        let digest = snapshot_digest(&snapshot).unwrap();
        let record = seal(
            &*store.protector,
            "dictionary",
            &case,
            &legacy,
            RevisionPayload {
                engine_version: DICTIONARY_ENGINE_VERSION,
                created_at: loaded.revision.created_at,
                previous: Some(historical.clone()),
                snapshot,
                digest,
            },
        )
        .unwrap();
        if version == 99 {
            assert!(matches!(
                decode_revision(
                    &*store.protector,
                    &case,
                    &legacy,
                    Some(&historical),
                    &record
                ),
                Err(StoreError::UnsupportedPayload)
            ));
        } else {
            store
                .connection
                .execute(
                    "INSERT INTO revisions VALUES (?1, ?2, ?3, ?4)",
                    params![case, legacy, historical, record],
                )
                .unwrap();
        }
    }
    loaded.case.active_revision = legacy.clone();
    update_case(&store.connection, &*store.protector, &loaded.case).unwrap();
    drop(store);

    let mut store = open(&path);
    let mut current = store.open_case(&case).unwrap().revision;
    assert_eq!(current.id, legacy);
    assert_eq!(current.dictionary.restore(emitted).plain_text, source);
    assert_eq!(
        store
            .commit_dictionary(&case, &legacy, &current.dictionary)
            .unwrap(),
        legacy
    );
    process(
        b"nouveau@example.invalid",
        &mut Fixture,
        &mut current.dictionary,
    )
    .unwrap();
    let next = store
        .commit_dictionary(&case, &legacy, &current.dictionary)
        .unwrap();
    assert_ne!(next, legacy);
    drop(store);

    let store = open(&path);
    for id in [&legacy, &next] {
        assert_eq!(
            store
                .revision(&case, id)
                .unwrap()
                .dictionary
                .restore(emitted)
                .plain_text,
            source
        );
    }
    assert_eq!(
        store
            .revision(&case, &historical)
            .unwrap()
            .dictionary
            .restore(std::str::from_utf8(&artifact).unwrap())
            .plain_text,
        ORIGINAL
    );
}

/// A dossier saved by the removed lexical route (CP4) still opens and restores.
#[test]
fn a_dossier_written_by_the_lexical_route_still_opens_and_restores() {
    let dossier: serde_json::Value = serde_json::from_str(include_str!(
        "../../../anonym-core/tests/fixtures/cp4/dossier.json"
    ))
    .unwrap();
    let dictionary =
        TxtSession::from_snapshot(serde_json::from_value(dossier["dictionary"].clone()).unwrap())
            .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cases.db");
    let mut store = open(&path);
    let mut case = store.create_case("synthetique").unwrap();
    let revision = random_id().unwrap();
    insert_revision(
        &store.connection,
        &*store.protector,
        &case.id,
        &revision,
        Some(&case.active_revision),
        &dictionary,
        now().unwrap(),
    )
    .unwrap();
    case.active_revision = revision;
    update_case(&store.connection, &*store.protector, &case).unwrap();
    drop(store);
    let loaded = open(&path).open_case(&case.id).unwrap();
    assert_eq!(
        loaded
            .revision
            .dictionary
            .restore(dossier["export"].as_str().unwrap())
            .plain_text,
        dossier["source"].as_str().unwrap()
    );
}
