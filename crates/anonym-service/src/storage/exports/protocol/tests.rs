use super::*;
use crate::storage::tests::{Fixture, read_sqlite_file};
use std::collections::BTreeMap;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

const FIRST: &str = "first-confidential@c01.invalid";
const SECOND: &str = "second-confidential@c01.invalid";
const SOURCE: &str = "second-confidential-title.txt";
const TARGET: &str = "second-confidential-destination.txt";
const DB: &str = "cases.db";

fn open(path: &Path) -> Store {
    #[cfg(windows)]
    return Store::open_test_native(path).unwrap();
    #[cfg(not(windows))]
    return crate::storage::tests::open(path);
}

fn export(
    store: &mut Store,
    case: &str,
    head: &str,
    root: &Path,
) -> Result<ExportRecord, ExportError> {
    store.export_txt(
        case,
        head,
        store
            .txt_inspection(case, head)?
            .inspect_txt(&root.join(SOURCE), &mut Fixture)?,
        &root.join(TARGET),
    )
}

struct Setup {
    root: tempfile::TempDir,
    case_id: String,
    old: ExportRecord,
    old_bytes: Vec<u8>,
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let mut store = open(&root.path().join(DB));
        let case = store.create_case("Synthetic C01C").unwrap();
        let source = root.path().join("first.txt");
        fs::write(&source, FIRST).unwrap();
        fs::write(root.path().join(SOURCE), SECOND).unwrap();
        let target = root.path().join("first-out.txt");
        let old = store
            .export_txt(
                &case.id,
                &case.active_revision,
                store
                    .txt_inspection(&case.id, &case.active_revision)
                    .unwrap()
                    .inspect_txt(&source, &mut Fixture)
                    .unwrap(),
                &target,
            )
            .unwrap();
        let old_bytes = fs::read(target).unwrap();
        Self {
            root,
            case_id: case.id,
            old,
            old_bytes,
        }
    }

    fn store(&self) -> Store {
        open(&self.root.path().join(DB))
    }

    fn inspect(&self, store: &Store, path: &Path) -> TxtDraft {
        store
            .txt_inspection(&self.case_id, &self.old.revision_id)
            .unwrap()
            .inspect_txt(path, &mut Fixture)
            .unwrap()
    }

    fn extra(&self, store: &Store) -> Option<String> {
        store
            .list_exports(&self.case_id)
            .unwrap()
            .into_iter()
            .find(|id| id != &self.old.id)
    }

    fn assert_history(&self, store: &Store) {
        assert_eq!(
            fs::read(self.root.path().join("first.txt")).unwrap(),
            FIRST.as_bytes()
        );
        assert_eq!(
            fs::read(self.root.path().join(SOURCE)).unwrap(),
            SECOND.as_bytes()
        );
        assert_eq!(
            fs::read(&self.old.document.destination_path).unwrap(),
            self.old_bytes
        );
        store.verify_export(&self.old.id).unwrap();
        assert_eq!(
            store
                .revision(&self.case_id, &self.old.revision_id)
                .unwrap()
                .dictionary
                .restore(std::str::from_utf8(&self.old_bytes).unwrap())
                .plain_text,
            FIRST,
        );
        let root = store
            .revision(&self.case_id, &self.old.revision_id)
            .unwrap()
            .previous
            .unwrap();
        store.revision(&self.case_id, &root).unwrap();
    }

    fn assert_export(&self, store: &Store, id: &str) {
        let record = store.export_record(id).unwrap();
        let bytes = fs::read(self.root.path().join(TARGET)).unwrap();
        assert_eq!(
            store
                .revision(&self.case_id, &record.revision_id)
                .unwrap()
                .dictionary
                .restore(std::str::from_utf8(&bytes).unwrap())
                .plain_text,
            SECOND,
        );
        assert_eq!(record.document.statistics["substitutions"], 1);
        assert_eq!(record.document.source_name, SOURCE);
        assert_eq!(record.document.destination_name, TARGET);
        assert_eq!(record.document.source_size, SECOND.len() as u64);
        assert_eq!(
            record.document.source_sha256,
            <[u8; 32]>::from(Sha256::digest(SECOND))
        );
        assert_eq!(
            record.document.export_sha256,
            <[u8; 32]>::from(Sha256::digest(bytes))
        );
        if record.state == ExportState::Published {
            store
                .use_verified_export(id, |path| {
                    assert_eq!(path, record.document.destination_path);
                    Ok(())
                })
                .unwrap();
        }
    }

    fn worker(&self, boundary: Boundary) -> Child {
        let name = format!(
            "{}::interrupted_worker",
            module_path!().split_once("::").unwrap().1
        );
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env("PC_C01C_ROOT", self.root.path())
            .env("PC_C01C_CASE", &self.case_id)
            .env("PC_C01C_HEAD", &self.old.revision_id)
            .env("PC_C01C_PHASE", (boundary as u32).to_string())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (ready, checkpoint) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                if line.trim() == "C01C checkpoint" {
                    let _ = ready.send(());
                    break;
                }
            }
        });
        if checkpoint
            .recv_timeout(std::time::Duration::from_secs(30))
            .is_err()
        {
            let _ = child.kill();
            let status = child.wait().unwrap();
            panic!("worker did not reach injection boundary: {status}");
        }
        child
    }

    fn crash(&self, boundary: Boundary) {
        kill(self.worker(boundary));
    }
}

fn kill(mut child: Child) {
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
}

#[test]
fn interrupted_worker() {
    let Some(root) = std::env::var_os("PC_C01C_ROOT").map(PathBuf::from) else {
        return;
    };
    let phase: u32 = std::env::var("PC_C01C_PHASE").unwrap().parse().unwrap();
    let fault = |point: Boundary| {
        if point as u32 == phase {
            println!("C01C checkpoint");
            std::io::stdout().flush().unwrap();
            loop {
                std::thread::park();
            }
        }
    };
    let mut store = open(&root.join(DB));
    if phase == Boundary::Recovering as u32 {
        store.recover_exports_at(fault).unwrap();
    } else {
        let case = std::env::var("PC_C01C_CASE").unwrap();
        let head = std::env::var("PC_C01C_HEAD").unwrap();
        let mut draft = store
            .txt_inspection(&case, &head)
            .unwrap()
            .inspect_txt(&root.join(SOURCE), &mut Fixture)
            .unwrap();
        // Without an existing file this changes nothing.
        draft.confirm_replacement(&root.join(TARGET)).unwrap();
        store
            .export_txt_at(&case, &head, draft, &root.join(TARGET), fault)
            .unwrap();
    }
}

#[test]
fn killed_process_at_each_boundary_recovers_idempotently() {
    use Boundary::*;
    use ExportState::{Aborted, Attention};
    for (boundary, expected) in [
        (BeforeTransaction, None),
        (InTransaction, None),
        (Committed, Some(Aborted)),
        (Created, Some(Attention)),
        (Writing, Some(Attention)),
        (Written, Some(ExportState::Published)),
        (Ready, Some(ExportState::Published)),
        (BeforePublish, Some(ExportState::Published)),
        (Published, Some(ExportState::Published)),
        (BeforeSuccess, Some(ExportState::Published)),
    ] {
        let setup = Setup::new();
        setup.crash(boundary);
        let mut store = setup.store();
        setup.assert_history(&store);
        let id = setup.extra(&store);
        if matches!(boundary, Published | BeforeSuccess) {
            setup.assert_export(&store, id.as_deref().unwrap());
        } else {
            assert!(!setup.root.path().join(TARGET).exists());
        }
        if boundary == Ready {
            setup.crash(Recovering);
        }
        let results = store.recover_exports().unwrap();
        assert_eq!(results.len(), usize::from(expected.is_some()));
        if let Some(expected) = expected {
            let id = id.unwrap();
            assert_eq!(results[0].outcome, Ok(expected));
            let record = store.export_record(&id).unwrap();
            assert_eq!(record.state, expected);
            store.revision(&setup.case_id, &record.revision_id).unwrap();
            if expected == ExportState::Published {
                setup.assert_export(&store, &id);
            } else {
                assert!(!setup.root.path().join(TARGET).exists());
            }
        } else {
            assert!(id.is_none());
            assert_eq!(
                store.open_case(&setup.case_id).unwrap().revision.id,
                setup.old.revision_id
            );
        }
        let again = store.recover_exports().unwrap();
        if expected == Some(Attention) {
            assert_eq!(again, results);
        } else {
            assert!(again.is_empty());
        }
        setup.assert_history(&store);
    }
}

#[test]
fn external_missing_and_modified_files_are_never_reported_as_success() {
    for mode in [
        "external",
        "identical",
        "foreign-temp",
        "removed",
        "changed",
        "source-changed",
        "corrupt",
        "corrupt-dictionary",
    ] {
        let setup = Setup::new();
        setup.crash(if matches!(mode, "removed" | "changed") {
            Boundary::Published
        } else {
            Boundary::Ready
        });
        let mut store = setup.store();
        let id = setup.extra(&store).unwrap();
        let record = store.export_record(&id).unwrap();
        let temp = temporary_path(&record).unwrap();
        let target = setup.root.path().join(TARGET);
        let source = setup.root.path().join(SOURCE);
        match mode {
            "external" => fs::write(&target, b"external").unwrap(),
            "identical" => {
                fs::copy(&temp, &target).unwrap();
            }
            "foreign-temp" => {
                let bytes = fs::read(&temp).unwrap();
                fs::rename(&temp, temp.with_extension("other")).unwrap();
                fs::write(&temp, bytes).unwrap();
            }
            "removed" => fs::remove_file(&target).unwrap(),
            "changed" => fs::write(&target, b"changed").unwrap(),
            "source-changed" => fs::write(&source, b"different").unwrap(),
            "corrupt" => {
                store
                    .connection
                    .execute(
                        "UPDATE exports SET state = 'published' WHERE id = ?1",
                        [&id],
                    )
                    .unwrap();
            }
            "corrupt-dictionary" => {
                store
                    .connection
                    .execute_batch("DROP TRIGGER immutable_revision")
                    .unwrap();
                store
                    .connection
                    .execute(
                        "UPDATE revisions SET protected = x'00' WHERE id = ?1",
                        [&record.revision_id],
                    )
                    .unwrap();
            }
            _ => unreachable!(),
        }
        let originals = [&target, &temp].map(|path| fs::read(path).ok());
        let results = store.recover_exports().unwrap();
        if mode.starts_with("corrupt") {
            assert!(results[0].outcome.is_err());
            assert!(store.delete_case(&setup.case_id).is_err());
        } else {
            assert_eq!(results[0].outcome, Ok(ExportState::Attention));
            assert_eq!(
                store.delete_case(&setup.case_id),
                Err(StoreError::ExportPending)
            );
        }
        assert_eq!(store.recover_exports().unwrap(), results);
        assert_eq!([&target, &temp].map(|path| fs::read(path).ok()), originals);
        if mode != "source-changed" {
            setup.assert_history(&store);
        }
    }
}

#[test]
fn recovery_keeps_the_exact_revision_even_if_the_case_head_has_advanced() {
    let setup = Setup::new();
    setup.crash(Boundary::Ready);
    let mut store = setup.store();
    let id = setup.extra(&store).unwrap();
    let historical = store.export_record(&id).unwrap().revision_id;
    let mut loaded = store.open_case(&setup.case_id).unwrap();
    anonym_core::txt::process(
        b"Contact additionnel: future@c01.invalid.",
        &mut Fixture,
        &mut loaded.revision.dictionary,
    )
    .unwrap();
    // Normal C01C writers refuse to advance an active export. Simulate an already
    // superseded head to exercise the journal's independent historical reference.
    let next = random_id().unwrap();
    let tx = store.connection.transaction().unwrap();
    let date = now().unwrap();
    insert_revision(
        &tx,
        &*store.protector,
        &setup.case_id,
        &next,
        Some(&historical),
        &loaded.revision.dictionary,
        date,
    )
    .unwrap();
    loaded.case.active_revision.clone_from(&next);
    update_case(&tx, &*store.protector, &loaded.case).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        store.recover_exports().unwrap()[0].outcome,
        Ok(ExportState::Published)
    );
    assert_eq!(store.export_record(&id).unwrap().revision_id, historical);
    assert_eq!(store.open_case(&setup.case_id).unwrap().revision.id, next);
    setup.assert_export(&store, &id);
    setup.assert_history(&store);
}

#[test]
fn independent_process_and_case_writers_observe_active_export() {
    let setup = Setup::new();
    let mut store = setup.store();
    let other = store.create_case("Second synthetic case").unwrap();
    let child = setup.worker(Boundary::Committed);
    assert!(matches!(
        store.recover_exports(),
        Err(ExportError::Store(StoreError::Busy))
    ));
    assert!(matches!(
        export(
            &mut store,
            &other.id,
            &other.active_revision,
            setup.root.path()
        ),
        Err(ExportError::Store(StoreError::Busy))
    ));
    assert_eq!(
        store.delete_case(&setup.case_id),
        Err(StoreError::ExportPending)
    );
    let current = store.open_case(&setup.case_id).unwrap().revision;
    assert!(matches!(
        export(&mut store, &setup.case_id, &current.id, setup.root.path()),
        Err(ExportError::Store(StoreError::Busy))
    ));
    assert_eq!(
        store.commit_dictionary(&setup.case_id, &current.id, &current.dictionary),
        Err(StoreError::ExportPending)
    );
    let mut independent = store
        .revision(&other.id, &other.active_revision)
        .unwrap()
        .dictionary;
    anonym_core::txt::process(SECOND.as_bytes(), &mut Fixture, &mut independent).unwrap();
    let other_head = store
        .commit_dictionary(&other.id, &other.active_revision, &independent)
        .unwrap();
    assert_ne!(other_head, other.active_revision);
    kill(child);
    assert_eq!(
        store.recover_exports().unwrap()[0].outcome,
        Ok(ExportState::Aborted)
    );
    assert!(matches!(
        export(
            &mut store,
            &setup.case_id,
            &setup.old.revision_id,
            setup.root.path()
        ),
        Err(ExportError::Store(StoreError::Conflict))
    ));
    let record = export(&mut store, &setup.case_id, &current.id, setup.root.path()).unwrap();
    assert!(matches!(
        export(&mut store, &other.id, &other_head, setup.root.path()),
        Err(ExportError::DestinationOccupied)
    ));
    setup.assert_export(&store, &record.id);
    setup.assert_history(&store);
    store.delete_case(&setup.case_id).unwrap();
    assert!(store.list_exports(&other.id).unwrap().is_empty());
    assert!(setup.root.path().join(TARGET).exists());
}

#[test]
fn separate_databases_racing_to_one_destination_cannot_clobber_the_winner() {
    let setup = Setup::new();
    let mut store = setup.store();
    let root = setup.root.path();
    let second_db = root.join("independent.db");
    let winner = std::cell::OnceCell::new();
    let error = store.export_txt_at(
        &setup.case_id,
        &setup.old.revision_id,
        setup.inspect(&store, &root.join(SOURCE)),
        &root.join(TARGET),
        |boundary| {
            if boundary == Boundary::BeforePublish {
                let mut other = open(&second_db);
                let case = other.create_case("Synthetic independent case").unwrap();
                let record = export(&mut other, &case.id, &case.active_revision, root).unwrap();
                winner.set(record.id).unwrap();
            }
        },
    );
    assert!(matches!(error, Err(ExportError::FileSystem)));
    let output = fs::read(root.join(TARGET)).unwrap();
    let other = open(&second_db);
    let id = winner.get().unwrap();
    other.verify_export(id).unwrap();
    assert_eq!(
        store.recover_exports().unwrap()[0].outcome,
        Ok(ExportState::Attention)
    );
    assert_eq!(fs::read(root.join(TARGET)).unwrap(), output);
    other.verify_export(id).unwrap();
    setup.assert_history(&store);
}

#[test]
fn destination_and_source_controls_and_final_verification() {
    let setup = Setup::new();
    let mut store = setup.store();
    let source = setup.root.path().join(SOURCE);
    let alias = setup.root.path().join("alias.txt");
    fs::hard_link(&source, &alias).unwrap();
    for path in [&source, &alias] {
        assert!(matches!(
            store.export_txt(
                &setup.case_id,
                &setup.old.revision_id,
                setup.inspect(&store, &source),
                path,
            ),
            Err(ExportError::File(files::Error::OriginalDestination))
        ));
    }
    let draft = setup.inspect(&store, &source);
    fs::write(&source, b"different").unwrap();
    assert!(matches!(
        store.export_txt(
            &setup.case_id,
            &setup.old.revision_id,
            draft,
            &setup.root.path().join(TARGET),
        ),
        Err(ExportError::SourceChanged)
    ));
    fs::write(&source, SECOND).unwrap();
    let record = export(
        &mut store,
        &setup.case_id,
        &setup.old.revision_id,
        setup.root.path(),
    )
    .unwrap();
    setup.assert_export(&store, &record.id);
    fs::write(&record.document.destination_path, b"changed").unwrap();
    assert_eq!(
        store.verify_export(&record.id),
        Err(ExportError::ArtifactChanged)
    );
    fs::remove_file(&record.document.destination_path).unwrap();
    assert_eq!(
        store.verify_export(&record.id),
        Err(ExportError::ArtifactMissing)
    );
}

#[test]
fn v1_migrates_with_history_and_rolls_back_on_invalid_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB);
    let mut store = open(&path);
    let case = store.create_case("Old case").unwrap();
    store
        .connection
        .execute_batch(
            "DROP TRIGGER case_with_unresolved_export;
         DROP TABLE export_history_visibility; DROP TABLE review_snapshots; DROP TABLE exports; DROP TABLE documents; PRAGMA user_version = 1;",
        )
        .unwrap();
    drop(store);
    let store = open(&path);
    assert!(store.list_exports(&case.id).unwrap().is_empty());
    store.revision(&case.id, &case.active_revision).unwrap();
    store
        .connection
        .execute_batch(
            "DROP TRIGGER case_with_unresolved_export;
         DROP TABLE export_history_visibility; DROP TABLE review_snapshots; DROP TABLE exports; DROP TABLE documents;
         CREATE TABLE exports (old INTEGER); PRAGMA user_version = 1;",
        )
        .unwrap();
    drop(store);
    let raw = Connection::open(&path).unwrap();
    #[cfg(windows)]
    let protection = Box::new(crate::storage::windows::Dpapi);
    #[cfg(not(windows))]
    let protection = Box::new(crate::storage::tests::TestProtector);
    assert!(Store::open_with(&path, protection).is_err());
    let version: i64 = raw
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1);
    let created: i64 = raw
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name = 'documents'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(created, 0);
}

#[test]
fn confidential_metadata_and_original_markers_stay_out_of_artifacts() {
    for mode in ["DELETE", "WAL"] {
        let setup = Setup::new();
        let mut store = setup.store();
        let chosen: String = store
            .connection
            .pragma_update_and_check(None, "journal_mode", mode, |r| r.get(0))
            .unwrap();
        assert_eq!(chosen.to_ascii_uppercase(), mode);
        let check = |path: &Path| {
            let bytes = read_sqlite_file(path);
            for marker in [FIRST, SECOND, SOURCE, TARGET, "Synthetic C01C"] {
                assert!(
                    !bytes
                        .windows(marker.len())
                        .any(|window| window == marker.as_bytes())
                );
            }
        };
        let root = setup.root.path();
        store
            .export_txt_at(
                &setup.case_id,
                &setup.old.revision_id,
                setup.inspect(&store, &root.join(SOURCE)),
                &root.join(TARGET),
                |boundary| {
                    if boundary == Boundary::InTransaction {
                        check(&root.join(DB));
                        if mode == "WAL" {
                            check(&root.join("cases.db-wal"));
                            check(&root.join("cases.db-shm"));
                        } else {
                            check(&root.join("cases.db-journal"));
                        }
                    }
                    if boundary == Boundary::Written {
                        for entry in fs::read_dir(root).unwrap() {
                            let path = entry.unwrap().path();
                            if path.extension().is_some_and(|ext| ext == "tmp") {
                                check(&path);
                            }
                        }
                    }
                },
            )
            .unwrap();
        check(&root.join(DB));
        check(&root.join("cases.exports-lock"));
        if mode == "WAL" {
            check(&root.join("cases.db-wal"));
        }
    }
}

#[test]
#[ignore = "benchmark"]
fn benchmark_durable_txt() {
    use std::{hint::black_box, time::Instant};

    let root = tempfile::tempdir().unwrap();
    let db = root.path().join(DB);
    let source = root.path().join("input.txt");
    let input = format!(
        "Contact {SECOND}.\n{}",
        "Texte synthétique de mesure.\n".repeat(9000)
    );
    fs::write(&source, &input).unwrap();
    let mode = std::env::var("PC_C01C_BENCHMARK").unwrap_or_else(|_| "both".into());
    let mut store = (mode != "legacy").then(|| open(&db));
    let mut legacy = Vec::new();
    let mut durable = Vec::new();
    for run in 0..15 {
        if mode != "durable" {
            let destination = root.path().join(format!("legacy-{run}.txt"));
            let start = Instant::now();
            let (source_ref, bytes) = files::read_source(&source).unwrap();
            let mut session = TxtSession::new().unwrap();
            let output = anonym_core::txt::process(&bytes, &mut Fixture, &mut session).unwrap();
            let target =
                files::inspect_destination(&destination, std::iter::once(&source_ref)).unwrap();
            black_box(files::publish(target, std::iter::once(&source_ref), &output.bytes).unwrap());
            legacy.push(start.elapsed());
        }
        if let Some(store) = &mut store {
            let case = store.create_case("Benchmark").unwrap();
            let start = Instant::now();
            let draft = store
                .txt_inspection(&case.id, &case.active_revision)
                .unwrap()
                .inspect_txt(&source, &mut Fixture)
                .unwrap();
            black_box(
                store
                    .export_txt(
                        &case.id,
                        &case.active_revision,
                        draft,
                        &root.path().join(format!("durable-{run}.txt")),
                    )
                    .unwrap(),
            );
            durable.push(start.elapsed());
        }
    }
    let wal = fs::metadata(root.path().join("cases.db-wal")).map_or(0, |info| info.len());
    let shm = fs::metadata(root.path().join("cases.db-shm")).map_or(0, |info| info.len());
    drop(store);
    let db = fs::metadata(db).map_or(0, |info| info.len());
    for (name, mut samples) in [("legacy", legacy), ("durable", durable)] {
        if !samples.is_empty() {
            samples.sort();
            println!(
                "path={name} bytes={} median_ms={:.3} database_bytes={db} open_wal_bytes={wal} open_shm_bytes={shm}",
                input.len(),
                samples[7].as_secs_f64() * 1000.0
            );
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::GetCurrentProcess,
        };
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        counters.cb = std::mem::size_of_val(&counters) as u32;
        assert_ne!(
            unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) },
            0
        );
        println!(
            "peak_working_set_kib={}",
            counters.PeakWorkingSetSize / 1024
        );
    }
}

#[test]
fn pending_identifier_blocks_preview_and_publication_until_explicitly_resolved() {
    use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};

    struct MalformedIban;
    impl InferenceEngine for MalformedIban {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            let start = input.text.find("FR00").unwrap();
            Ok(vec![EntitySpan {
                start,
                end: start + "FR00 0000 0000".len(),
                label: "iban".into(),
                score: 0.99,
            }])
        }
    }

    let setup = Setup::new();
    let mut store = setup.store();
    let head = &setup.old.revision_id;
    let input = "IBAN : FR00 0000 0000\r\n";
    let source = setup.root.path().join("identifier.txt");
    let destination = setup.root.path().join("identifier-out.txt");
    fs::write(&source, input).unwrap();
    let mut draft = store
        .txt_inspection(&setup.case_id, head)
        .unwrap()
        .inspect_txt(&source, &mut MalformedIban)
        .unwrap();
    assert_eq!(draft.report().identifier_reviews().len(), 1);
    assert!(matches!(
        store.preview_txt(&setup.case_id, head, &mut draft),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    assert!(matches!(
        store.export_txt(&setup.case_id, head, draft.clone(), &destination),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    assert!(!destination.exists());
    assert_eq!(store.case(&setup.case_id).unwrap().active_revision, *head);

    draft
        .report_mut()
        .resolve_identifier_reviews(&[true])
        .unwrap();
    let preview = store.preview_txt(&setup.case_id, head, &mut draft).unwrap();
    let export = store
        .export_txt(&setup.case_id, head, draft, &destination)
        .unwrap();
    assert_eq!(fs::read_to_string(destination).unwrap(), preview.text);
    assert_eq!(
        store
            .revision(&setup.case_id, &export.revision_id)
            .unwrap()
            .dictionary
            .restore(&preview.text)
            .plain_text,
        input
    );
}

#[test]
fn ambiguous_alias_gates_publication_and_confirmed_alias_survives_reopen() {
    use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};

    struct People;
    impl InferenceEngine for People {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(["Zoé Varenne", "Aline Varenne"]
                .into_iter()
                .map(|name| {
                    let start = input.text.find(name).unwrap();
                    EntitySpan {
                        start,
                        end: start + name.len(),
                        label: "person".into(),
                        score: 0.99,
                    }
                })
                .collect())
        }
    }

    let setup = Setup::new();
    let mut store = setup.store();
    let head = &setup.old.revision_id;
    let input = "Zoé Varenne et Aline Varenne. Bonjour Zoé, je vous écoute. Mme Varenne confirme.";
    let source = setup.root.path().join("aliases.txt");
    let destination = setup.root.path().join("aliases-out.txt");
    fs::write(&source, input).unwrap();
    let mut draft = store
        .txt_inspection(&setup.case_id, head)
        .unwrap()
        .inspect_txt(&source, &mut People)
        .unwrap();
    assert_eq!(draft.report().identifier_reviews().len(), 1);
    let flagged = draft.report().identifier_reviews()[0].span();
    assert_eq!(&input[flagged.start..flagged.end], "Varenne");
    assert!(matches!(
        store.preview_txt(&setup.case_id, head, &mut draft),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    assert!(matches!(
        store.export_txt(&setup.case_id, head, draft.clone(), &destination),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    assert!(!destination.exists());
    assert_eq!(store.case(&setup.case_id).unwrap().active_revision, *head);

    draft
        .report_mut()
        .resolve_identifier_reviews(&[false])
        .unwrap();
    let export = store
        .export_txt(&setup.case_id, head, draft, &destination)
        .unwrap();
    drop(store);
    let store = setup.store();
    let emitted = fs::read_to_string(destination).unwrap();
    assert!(emitted.contains("Mme Varenne confirme."));
    assert!(!emitted.contains("Bonjour Zoé,"));
    assert_eq!(fs::read(source).unwrap(), input.as_bytes());
    assert_eq!(
        store
            .revision(&setup.case_id, &export.revision_id)
            .unwrap()
            .dictionary
            .restore(&emitted)
            .plain_text,
        input
    );
    setup.assert_history(&store);
}

#[test]
fn revision_scoped_aliases_reopen_restore_and_reject_failed_operations() {
    use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};

    struct Names;
    impl InferenceEngine for Names {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(["Éloïse Brumelle", "Lise Brumelle"]
                .into_iter()
                .filter_map(|name| {
                    let start = input.text.find(name)?;
                    Some(EntitySpan {
                        start,
                        end: start + name.len(),
                        label: "person".into(),
                        score: 0.99,
                    })
                })
                .collect())
        }
    }

    struct Fails;
    impl InferenceEngine for Fails {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Err(InferenceError::InvalidOutput)
        }
    }

    let root = tempfile::tempdir().unwrap();
    let db = root.path().join(DB);
    let source_a = root.path().join("a.txt");
    let source_b = root.path().join("b.txt");
    let source_conflict = root.path().join("conflict.txt");
    let target_a = root.path().join("a-out.txt");
    let target_b = root.path().join("b-out.txt");
    let target_conflict = root.path().join("conflict-out.txt");
    let a = "\u{feff}Mme Éloïse Brumelle confirme.\r\n";
    let b = "Mme Brumelle confirme.\r\nUne brumelle ordinaire.\r\n";
    let conflict = "Mme Lise Brumelle a parlé. Mme Brumelle confirme.\r\n";
    fs::write(&source_a, a).unwrap();
    fs::write(&source_b, b).unwrap();
    fs::write(&source_conflict, conflict).unwrap();

    let mut store = open(&db);
    let case = store.create_case("M4E.5 A and B").unwrap();
    let inspect = |store: &Store, case_id: &str, head: &str, path: &Path| {
        store
            .txt_inspection(case_id, head)
            .unwrap()
            .inspect_txt(path, &mut Names)
            .unwrap()
    };
    let draft = inspect(&store, &case.id, &case.active_revision, &source_a);
    let export_a = store
        .export_txt(&case.id, &case.active_revision, draft, &target_a)
        .unwrap();
    drop(store);

    let mut store = open(&db);
    let head_a = store.open_case(&case.id).unwrap().revision.id;
    assert_eq!(head_a, export_a.revision_id);
    let mut draft = inspect(&store, &case.id, &head_a, &source_b);
    assert_eq!(draft.report().entities.len(), 1);
    let alias = draft.report().entities[0].span();
    assert_eq!(&draft.text()[alias.start..alias.end], "Brumelle");

    let other = store.create_case("Independent M4E.5 case").unwrap();
    let mut other_draft = inspect(&store, &other.id, &other.active_revision, &source_b);
    assert!(other_draft.report().entities.is_empty());
    assert!(matches!(
        store.preview_txt(&other.id, &other.active_revision, &mut draft.clone()),
        Err(ExportError::Store(StoreError::Conflict))
    ));
    *other_draft.report_mut() = draft.report().clone();
    assert!(matches!(
        store.preview_txt(&other.id, &other.active_revision, &mut other_draft),
        Err(ExportError::Txt(TxtError::StaleReport))
    ));
    assert!(matches!(
        store
            .txt_inspection(&case.id, &head_a)
            .unwrap()
            .inspect_txt(&source_b, &mut Fails),
        Err(ExportError::Txt(TxtError::Inference(_)))
    ));
    let stale = draft.clone();
    let preview = store.preview_txt(&case.id, &head_a, &mut draft).unwrap();
    let export_b = store
        .export_txt(&case.id, &head_a, draft, &target_b)
        .unwrap();
    let head_b = export_b.revision_id;
    assert_ne!(head_a, head_b);
    assert!(matches!(
        store.txt_inspection(&case.id, &head_a),
        Err(ExportError::Store(StoreError::Conflict))
    ));
    assert!(matches!(
        store.export_txt(&case.id, &head_a, stale, &target_conflict),
        Err(ExportError::Store(StoreError::Conflict))
    ));

    let before = store
        .revision(&case.id, &head_b)
        .unwrap()
        .dictionary
        .snapshot();
    let mut draft = inspect(&store, &case.id, &head_b, &source_conflict);
    assert_eq!(draft.report().identifier_reviews().len(), 1);
    assert!(matches!(
        store.export_txt(&case.id, &head_b, draft.clone(), &target_conflict),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    draft
        .report_mut()
        .resolve_identifier_reviews(&[true])
        .unwrap();
    assert!(matches!(
        store.export_txt(&case.id, &head_b, draft, &target_conflict),
        Err(ExportError::Txt(TxtError::IdentityConflict))
    ));
    assert!(!target_conflict.exists());
    drop(store);

    let store = open(&db);
    assert_eq!(store.case(&case.id).unwrap().active_revision, head_b);
    assert_eq!(store.list_exports(&case.id).unwrap().len(), 2);
    assert!(store.list_exports(&other.id).unwrap().is_empty());
    let latest = store.revision(&case.id, &head_b).unwrap().dictionary;
    assert!(latest.snapshot() == before);
    let output_a = fs::read_to_string(&target_a).unwrap();
    let output_b = fs::read_to_string(&target_b).unwrap();
    assert_eq!(output_b, preview.text);
    assert!(output_b.ends_with("Une brumelle ordinaire.\r\n"));
    let first = store.revision(&case.id, &head_a).unwrap().dictionary;
    assert!(latest.preserves(&first));
    assert_eq!(first.restore(&output_a).plain_text.as_bytes(), a.as_bytes());
    assert_eq!(
        latest.restore(&output_a).plain_text.as_bytes(),
        a.as_bytes()
    );
    assert_eq!(
        latest.restore(&output_b).plain_text.as_bytes(),
        b.as_bytes()
    );
    let full = first
        .mappings()
        .find(|item| item.original == "Éloïse Brumelle")
        .unwrap();
    let short = latest
        .mappings()
        .find(|item| item.original == "Brumelle")
        .unwrap();
    assert_eq!(
        full.pseudonym.split_whitespace().last(),
        Some(short.pseudonym.as_str())
    );
    assert_eq!(fs::read(&source_a).unwrap(), a.as_bytes());
    assert_eq!(fs::read(&source_b).unwrap(), b.as_bytes());
    // Pasted back, with or without its mark and its line endings.
    let pasted = |case: &str, text: &str| store.restore_pasted(case, text).unwrap();
    assert_eq!(pasted(&case.id, &output_a).plain_text, a);
    let typed = output_a.replace('\u{feff}', "").replace("\r\n", "\n");
    let restored = pasted(&case.id, &typed);
    assert_eq!(restored.plain_text, a.replace('\u{feff}', ""));
    assert!(restored.segments.iter().any(|segment| {
        segment.is_restored && segment.category == Some(anonym_core::txt::Category::Person)
    }));
    // An edited answer takes the current dictionary of the dossier.
    let edited = format!("{typed}Merci.");
    assert_eq!(
        pasted(&case.id, &edited).plain_text,
        latest.restore(&edited).plain_text
    );
    // Another dossier never gives its names.
    assert_eq!(pasted(&other.id, &output_a).restored_count, 0);
    store.verify_export(&export_a.id).unwrap();
    store.verify_export(&export_b.id).unwrap();
    #[cfg(windows)]
    {
        let bytes = read_sqlite_file(&db);
        for value in [
            "Éloïse Brumelle",
            "Brumelle",
            full.pseudonym.as_str(),
            short.pseudonym.as_str(),
        ] {
            assert!(
                !bytes
                    .windows(value.len())
                    .any(|window| window == value.as_bytes())
            );
        }
    }
}

#[test]
fn explicit_review_keeps_homonyms_separate_and_reuses_the_chosen_key_after_reopen() {
    use anonym_core::{
        inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
        txt::{ReviewDecision, ReviewReason},
    };

    struct Names;
    impl InferenceEngine for Names {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(["Éloïse Brumelle", "Lise Brumelle"]
                .into_iter()
                .flat_map(|name| {
                    input
                        .text
                        .match_indices(name)
                        .map(move |(start, _)| EntitySpan {
                            start,
                            end: start + name.len(),
                            label: "person".into(),
                            score: 0.99,
                        })
                })
                .collect())
        }
    }

    let root = tempfile::tempdir().unwrap();
    let db = root.path().join(DB);
    let mut store = open(&db);
    let case = store.create_case("M4F").unwrap();
    let a = "\u{feff}Mme Éloïse Brumelle et Mme Lise Brumelle. Mme Brumelle écrit. Mme Brumelle répond. Mme Brumelle signe.\r\n";
    let b = "Mme Brumelle confirme.\r\n";
    let mut head = case.active_revision;
    let mut written = Vec::new();
    for (index, input) in [a, b].into_iter().enumerate() {
        let path = root.path().join(format!("m4f-{index}.txt"));
        let target = root.path().join(format!("m4f-{index}.anon.txt"));
        fs::write(&path, input).unwrap();
        let mut draft = store
            .txt_inspection(&case.id, &head)
            .unwrap()
            .inspect_txt(&path, &mut Names)
            .unwrap();
        let plan = store
            .prepare_txt_review(&case.id, &head, &mut draft)
            .unwrap();
        assert_eq!(plan.pending.len(), if index == 0 { 3 } else { 1 });
        assert!(
            plan.pending
                .iter()
                .all(|item| matches!(item.reason, ReviewReason::IdentityConflict))
        );
        assert!(matches!(
            store.preview_txt(&case.id, &head, &mut draft),
            Err(ExportError::Txt(TxtError::ReviewRequired))
        ));
        assert!(matches!(
            draft.report_mut().resolve_review(
                &plan,
                &vec![
                    ReviewDecision::Link {
                        candidate: usize::MAX
                    };
                    plan.pending.len()
                ]
            ),
            Err(TxtError::InvalidSpan)
        ));
        assert!(!target.exists());
        assert_eq!(store.case(&case.id).unwrap().active_revision, head);
        let choose = |row: usize, name: &str| ReviewDecision::Link {
            candidate: plan.pending[row]
                .candidates
                .iter()
                .position(|candidate| candidate.original == name && (index == 0 || candidate.saved))
                .unwrap(),
        };
        let choices = if index == 0 {
            vec![
                choose(0, "Éloïse Brumelle"),
                choose(1, "Lise Brumelle"),
                ReviewDecision::Separate,
            ]
        } else {
            vec![choose(0, "Éloïse Brumelle")]
        };
        draft.report_mut().resolve_review(&plan, &choices).unwrap();
        let preview = store.preview_txt(&case.id, &head, &mut draft).unwrap();
        let published = store.export_txt(&case.id, &head, draft, &target).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), input);
        assert_eq!(fs::read_to_string(&target).unwrap(), preview.text);
        assert!(!preview.text.contains("Brumelle"));
        head = published.revision_id;
        written.push((head.clone(), preview.text, input));

        drop(store);
        store = open(&db);
        assert_eq!(store.open_case(&case.id).unwrap().revision.id, head);
    }
    let final_dictionary = store.revision(&case.id, &head).unwrap().dictionary;
    let match_keys = |output: &str| {
        final_dictionary
            .restore(output)
            .segments
            .into_iter()
            .filter(|segment| segment.text == "Brumelle")
            .map(|segment| segment.original_pseudonym.unwrap())
            .collect::<Vec<_>>()
    };
    let keys_a = match_keys(&written[0].1);
    let keys_b = match_keys(&written[1].1);
    assert_eq!(keys_a.len(), 3);
    assert_eq!(
        keys_a
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
    assert_eq!(keys_b, [keys_a[0].clone()]);
    for (revision, output, input) in written {
        assert_eq!(final_dictionary.restore(&output).plain_text, input);
        let historical = store.revision(&case.id, &revision).unwrap().dictionary;
        assert_eq!(historical.restore(&output).plain_text, input);
        assert!(final_dictionary.preserves(&historical));
    }
    let other = store.create_case("Independent M4F").unwrap();
    assert_eq!(
        store
            .open_case(&other.id)
            .unwrap()
            .revision
            .dictionary
            .mappings()
            .count(),
        0
    );
}

#[cfg(feature = "ocr-preview")]
mod manual_alias;
mod pdf;

#[cfg(feature = "ocr-preview")]
fn ocr_source(path: &Path, page_count: usize) -> crate::document::OcrReviewSource {
    let (source, bytes) = files::read_ocr_pdf_source(path).unwrap();
    // Models and rendering are exercised separately. Inject the same identity
    // and digest normally handed back by the successfully opened OCR renderer.
    crate::document::OcrReviewSource {
        source,
        digest: Sha256::digest(&bytes).into(),
        page_count,
    }
}

#[cfg(feature = "ocr-preview")]
#[test]
fn reviewed_ocr_markdown_publishes_only_approved_text_and_restores_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join(DB);
    let source = root.path().join("signed-scan.pdf");
    let target = root.path().join("safe.anon.md");
    fs::write(
        &source,
        include_bytes!("../../../../tests/fixtures/ocr-review/signed.pdf"),
    )
    .unwrap();
    let mut store = open(&database);
    let case = store.create_case("Synthetic OCR Markdown").unwrap();
    let exact = "Contact corrigé : corrected@ocr.invalid\n[ZONE MANUSCRITE NON TRANSCRITE]";
    let mut draft = store
        .txt_inspection(&case.id, &case.active_revision)
        .unwrap()
        .inspect_ocr(
            ocr_source(&source, 1),
            vec![OcrReviewedPage::Transcribed(exact.into())],
            &mut Fixture,
        )
        .unwrap();
    assert!(matches!(
        store.export_ocr_markdown(&case.id, &case.active_revision, draft.clone(), &target),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    store
        .prepare_txt_review(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    let preview = store
        .preview_txt_with_conflict(&case.id, &case.active_revision, &mut draft, &mut None)
        .unwrap();
    let record = store
        .export_ocr_markdown(&case.id, &case.active_revision, draft, &target)
        .unwrap();
    let artifact = fs::read_to_string(&target).unwrap();
    assert!(artifact.contains(&preview.text));
    assert!(!artifact.contains("corrected@ocr.invalid"));
    assert!(!artifact.contains("signed-scan.pdf"));
    fs::remove_file(source).unwrap();
    drop(store);
    let store = open(&database);
    let record = store.export_record(&record.id).unwrap();
    assert_eq!(record.state, ExportState::Published);
    assert_eq!(
        store
            .restore_pasted(&case.id, &artifact)
            .unwrap()
            .plain_text,
        exact
    );
    let transcript = store
        .original_markdown_projection(&record, &artifact)
        .unwrap()
        .unwrap();
    assert_eq!(
        store
            .revision(&case.id, &record.revision_id)
            .unwrap()
            .dictionary
            .restore(&transcript)
            .plain_text,
        exact
    );
    assert!(
        store
            .original_markdown_projection(&record, &(artifact + "x"))
            .unwrap()
            .is_none()
    );
}

#[cfg(feature = "ocr-preview")]
#[test]
fn raster_row_bands_export_with_approved_pseudonyms_and_keep_the_clipped_band() {
    use crate::ocr_preview::{self, Coverage, Line, Page, PageEvidence, orientation, structure};
    let (w, h) = (360, 245);
    let mut pixels = vec![255; w * h];
    for y in [20, 75, 130, 185] {
        for t in y..y + 43 {
            for x in 25..310 {
                pixels[t * w + x] = if t == y || t == y + 42 || matches!(x, 25 | 105 | 309) {
                    0
                } else {
                    200
                };
            }
        }
    }
    let mut table = ocr_preview::tatr_review::raster_table_for_test(
        &pixels,
        [360, 245],
        [0.06, 0.07, 0.89, 0.89],
    )
    .unwrap();
    table.cells.sort_by_key(|c| (c.row, c.col));
    assert_eq!(table.rows, 4);
    let values = [
        "first@synthetic.invalid",
        "41,63",
        "Suite",
        "52,86",
        "Encore",
        "63,54",
        "Dernière rangée",
        "74,52",
    ];
    let mut structure = structure::analyze(Vec::new(), structure::PageKind::Mixed);
    for (i, (cell, value)) in table.cells.iter_mut().zip(values).enumerate() {
        cell.lines.push(i);
        if i > 0 {
            structure.text.push('\n');
        }
        let start = structure.text.len();
        structure.text.push_str(value);
        let [l, t, r, b] = cell.bounds;
        let bounds = [
            l + 0.1 * (r - l),
            t + 0.1 * (b - t),
            l + 0.9 * (r - l),
            t + 0.8 * (b - t),
        ];
        structure.lines.push(structure::StructuredLine {
            text: value.into(),
            bounds,
            source: structure::Source::Native,
            start,
            end: structure.text.len(),
        });
    }
    let exact = structure.text.clone();
    let preview = Page {
        page: 0,
        page_count: 1,
        page_kind: crate::pdf::OcrPageKind::Mixed,
        image: String::new(),
        lines: structure
            .lines
            .iter()
            .map(|l| Line {
                text: l.text.clone(),
                bounds: l.bounds,
                pdf_bounds: None,
            })
            .collect(),
        coverage: Coverage::NeedsReview,
        notices: Vec::new(),
        orientation: orientation::Decision::unavailable(),
        structure,
        table_hints: Vec::new(),
        table_review: Default::default(),
        pdf_crop: [0.; 4],
        pdf_rotation: 0,
        #[cfg(windows)]
        tatr: None,
        evidence: PageEvidence {
            display_points: Some([360., 245.]),
            tatr_tables: vec![table],
            ..Default::default()
        },
    };
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.pdf");
    fs::write(
        &source,
        include_bytes!("../../../../tests/fixtures/ocr-review/signed.pdf"),
    )
    .unwrap();
    let target = root.path().join("output.anon.md");
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic separated bands").unwrap();
    let mut draft = store
        .txt_inspection(&case.id, &case.active_revision)
        .unwrap()
        .inspect_ocr(
            ocr_source(&source, 1),
            vec![OcrReviewedPage::Generated(
                crate::document_geometry::GeneratedPage::from_preview(exact.clone(), &preview),
            )],
            &mut Fixture,
        )
        .unwrap();
    let basis = anonym_core::txt::ReviewBasis::capture(draft.report()).unwrap();
    store
        .prepare_txt_review(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    let _ = store
        .preview_txt_with_conflict(&case.id, &case.active_revision, &mut draft, &mut None)
        .unwrap();
    draft
        .record_review(basis, Zeroizing::new("{}".into()))
        .unwrap();
    let record = store
        .export_ocr_markdown(&case.id, &case.active_revision, draft, &target)
        .unwrap();
    let export = fs::read_to_string(&target).unwrap();
    assert_eq!(export.matches("<tr>").count(), 4);
    assert!(
        export
            .lines()
            .any(|l| l.contains("Dernière rangée") && l.contains("74,52"))
    );
    assert!(!export.contains("first@synthetic.invalid"));
    let transcript = store
        .original_markdown_projection(&record, &export)
        .unwrap()
        .unwrap();
    assert_eq!(
        store
            .revision(&case.id, &record.revision_id)
            .unwrap()
            .dictionary
            .restore(&transcript)
            .plain_text,
        exact
    );
    drop(store);
    let mut store = open(&root.path().join(DB));
    let (mut resumed, _, _) = store
        .reopen_review(&case.id, &record.revision_id, &record.id)
        .unwrap();
    let plan = store
        .prepare_reopened_review(&case.id, &record.revision_id, &mut resumed)
        .unwrap();
    assert!(plan.pending.is_empty());
    assert_eq!(resumed.text(), exact);
    store
        .preview_txt(&case.id, &record.revision_id, &mut resumed)
        .unwrap();
    let second = root.path().join("again.anon.md");
    store
        .export_ocr_markdown(&case.id, &record.revision_id, resumed, &second)
        .unwrap();
    assert_eq!(fs::read_to_string(&second).unwrap(), export);
    assert_eq!(fs::read_to_string(&target).unwrap(), export);
}

#[cfg(feature = "ocr-preview")]
#[test]
fn reviewed_ocr_pdf_is_fresh_and_restores_the_corrected_transcript() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join(DB);
    let source = root.path().join("signed-scan.pdf");
    let target = root.path().join("safe.anon.pdf");
    let original = include_bytes!("../../../../tests/fixtures/ocr-review/signed.pdf");
    fs::write(&source, original).unwrap();
    let mut store = open(&database);
    let case = store.create_case("Synthetic OCR review").unwrap();
    let exact = "Contact corrigé : corrected@ocr.invalid\n[ZONE MANUSCRITE NON TRANSCRITE]";
    let mut draft = store
        .txt_inspection(&case.id, &case.active_revision)
        .unwrap()
        .inspect_ocr(
            ocr_source(&source, 1),
            vec![OcrReviewedPage::Transcribed(exact.into())],
            &mut Fixture,
        )
        .unwrap();
    assert_eq!(draft.text(), exact);
    assert!(matches!(
        store.export_ocr_pdf(&case.id, &case.active_revision, draft.clone(), &target),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    store
        .prepare_txt_review(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    let preview = store
        .preview_txt_with_conflict(&case.id, &case.active_revision, &mut draft, &mut None)
        .unwrap();
    assert!(!preview.text.contains("corrected@ocr.invalid"));
    assert!(preview.text.contains(OCR_MANUSCRIPT));
    assert!(matches!(
        store.export_ocr_pdf(&case.id, &case.active_revision, draft.clone(), &source),
        Err(ExportError::File(files::Error::OriginalDestination))
    ));
    fs::write(&source, b"source changed after transcription").unwrap();
    assert!(matches!(
        store.export_ocr_pdf(&case.id, &case.active_revision, draft.clone(), &target),
        Err(ExportError::SourceChanged)
    ));
    assert!(!target.exists());
    fs::write(&source, original).unwrap();
    let record = store
        .export_ocr_pdf(&case.id, &case.active_revision, draft, &target)
        .unwrap();
    assert_eq!(record.state, ExportState::Published);
    assert_eq!(record.document.statistics["ocr_pages_reviewed"], 1);
    assert_eq!(
        record.document.projection_sha256,
        Some(Sha256::digest(exact.as_bytes()).into())
    );
    drop(store);
    let store = open(&database);
    let released = store.read_pdf_export(&record.id).unwrap();
    assert_eq!(released, preview.text);
    assert_eq!(
        store
            .revision(&case.id, &record.revision_id)
            .unwrap()
            .dictionary
            .restore(&released)
            .plain_text,
        exact
    );
    assert_eq!(fs::read(&source).unwrap(), original);
    let bytes = fs::read(&target).unwrap();
    let output = lopdf::Document::load_mem(&bytes).unwrap();
    assert!(output.trailer.get(b"Info").is_err());
    let forbidden = [
        b"Metadata".as_slice(),
        b"OCProperties",
        b"OC",
        b"Annots",
        b"AcroForm",
        b"EmbeddedFiles",
        b"XObject",
    ];
    for object in output.objects.values() {
        let dictionary = match object {
            lopdf::Object::Dictionary(dict) => dict,
            lopdf::Object::Stream(stream) => &stream.dict,
            _ => continue,
        };
        assert!(forbidden.iter().all(|key| dictionary.get(key).is_err()));
        assert_ne!(
            dictionary
                .get(b"Subtype")
                .ok()
                .and_then(|item| item.as_name().ok()),
            Some(b"Image".as_slice())
        );
    }
    for source_only in [
        "FIXTURE_ONLY_PRIVATE_BASE_METADATA",
        "Lila Verne",
        "changed after transcription",
        "corrected@ocr.invalid",
    ] {
        assert!(!released.contains(source_only));
        assert!(
            !bytes
                .windows(source_only.len())
                .any(|part| part == source_only.as_bytes())
        );
    }
}

#[cfg(feature = "ocr-preview")]
#[test]
fn omitted_page_remains_visible_and_missing_review_cannot_start() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("multipage.pdf");
    fs::write(
        &source,
        include_bytes!("../../../../tests/fixtures/ocr-review/multipage.pdf"),
    )
    .unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic omission review").unwrap();
    let make = |store: &Store, pages| {
        store
            .txt_inspection(&case.id, &case.active_revision)
            .unwrap()
            .inspect_ocr(ocr_source(&source, 2), pages, &mut Fixture)
    };
    assert!(matches!(
        make(&store, vec![OcrReviewedPage::Omitted]),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    assert!(matches!(
        make(
            &store,
            vec![OcrReviewedPage::Omitted, OcrReviewedPage::Omitted]
        ),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    let mut draft = make(
        &store,
        vec![
            OcrReviewedPage::Corrected {
                text: "Contact corrigé : corrected@ocr.invalid".into(),
                frame: geometry::Frame {
                    displayed_pixels: Some([200, 300]),
                    ocr_input: Some(([0, 0, 200, 300], 90)),
                    ..geometry::Frame::default()
                },
            },
            OcrReviewedPage::Omitted,
        ],
    )
    .unwrap();
    let projection = draft.text().to_owned();
    assert_eq!(
        projection,
        format!("Contact corrigé : corrected@ocr.invalid\n\n{OCR_OMITTED_PAGE}")
    );
    let doc = draft.document_geometry().unwrap();
    assert!(doc.matches(&projection));
    assert_eq!(doc.pages()[0].anomalies, [geometry::Anomaly::UserEdited]);
    assert_eq!(doc.pages()[0].frame.ocr_input.unwrap().1, 90);
    assert_eq!(doc.pages()[1].anomalies, [geometry::Anomaly::PageOmitted]);
    assert!(doc.elements().iter().all(|element| element.shape.is_none()));
    assert_eq!(doc.elements()[2].bytes.end, projection.len());
    store
        .prepare_txt_review(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    let mut damaged = draft.clone();
    let start = projection.find(OCR_OMITTED_PAGE).unwrap();
    damaged
        .report_mut()
        .entities
        .push(anonym_core::txt::Detection::manual(
            ByteSpan {
                start,
                end: start + OCR_OMITTED_PAGE.len(),
            },
            anonym_core::txt::Category::Organization,
        ));
    assert!(
        store
            .preview_txt_with_conflict(&case.id, &case.active_revision, &mut damaged, &mut None,)
            .is_err()
    );
    let preview = store
        .preview_txt_with_conflict(&case.id, &case.active_revision, &mut draft, &mut None)
        .unwrap();
    assert!(preview.text.ends_with(OCR_OMITTED_PAGE));
    assert_eq!(
        preview.geometry_placements(),
        Some(&[geometry::Placement::Unassigned][..])
    );
    let target = root.path().join("safe.txt");
    let record = store
        .export_txt(&case.id, &case.active_revision, draft, &target)
        .unwrap();
    assert_eq!(record.document.statistics["ocr_pages_omitted"], 1);
    assert_ne!(record.revision_id, case.active_revision);
    assert_eq!(
        record.document.projection_sha256,
        Some(Sha256::digest(projection.as_bytes()).into())
    );
    drop(store);
    let store = open(&root.path().join(DB));
    let recovered = store.export_record(&record.id).unwrap();
    assert_eq!(recovered.revision_id, record.revision_id);
    assert_eq!(
        recovered.document.projection_sha256,
        record.document.projection_sha256
    );
    assert_eq!(
        store
            .revision(&case.id, &record.revision_id)
            .unwrap()
            .dictionary
            .restore(&preview.text)
            .plain_text,
        projection,
    );
    assert_eq!(fs::read_to_string(target).unwrap(), preview.text);
}

#[test]
fn guarded_txt_preview_publishes_neutral_masks_and_restores_after_reopen() {
    struct Names;
    impl anonym_core::inference::InferenceEngine for Names {
        fn infer(
            &mut self,
            input: anonym_core::inference::InferenceInput<'_>,
        ) -> Result<Vec<anonym_core::inference::EntitySpan>, anonym_core::inference::InferenceError>
        {
            let name = "Alba Rochedor";
            let start = input.text.find(name).unwrap();
            Ok(vec![anonym_core::inference::EntitySpan {
                start,
                end: start + name.len(),
                label: "person".into(),
                score: 0.96,
            }])
        }
    }

    let root = tempfile::tempdir().unwrap();
    let db = root.path().join(DB);
    let source = root.path().join("source.txt");
    let target = root.path().join("personnalise.anon.txt");
    let original = "\u{feff}Alba Rochedor écrit. Copie : Rochedor.\r\n";
    fs::write(&source, original).unwrap();
    let mut store = open(&db);
    let case = store.create_case("Export contrôlé").unwrap();
    let head = case.active_revision;
    let mut draft = store
        .txt_inspection(&case.id, &head)
        .unwrap()
        .inspect_txt(&source, &mut Names)
        .unwrap();
    let plan = store
        .prepare_txt_review(&case.id, &head, &mut draft)
        .unwrap();
    let mut edited = draft.report().clone();
    assert_eq!(
        draft
            .resolve_safe_export_review(
                &mut edited,
                &plan,
                &vec![anonym_core::txt::ReviewDecision::Automatic; plan.pending.len()]
            )
            .unwrap(),
        1
    );
    *draft.report_mut() = edited;
    let preview = store.preview_txt(&case.id, &head, &mut draft).unwrap();
    assert!(!preview.text.contains("Rochedor"));
    assert!(preview.text.contains("[IDENTITE_A_VERIFIER_"));
    assert!(!target.exists());
    let record = store.export_txt(&case.id, &head, draft, &target).unwrap();
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert_eq!(fs::read_to_string(&target).unwrap(), preview.text);
    drop(store);
    let store = open(&db);
    let dictionary = store
        .revision(&case.id, &record.revision_id)
        .unwrap()
        .dictionary;
    assert_eq!(dictionary.restore(&preview.text).plain_text, original);
}

#[test]
fn s2_restart_restores_product_evidence_and_group_proposals_without_inference() {
    use anonym_core::{
        inference::{
            EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
            NemoProfile,
        },
        txt::{
            ReviewBasis, ReviewDecision, ReviewEvidenceAvailability,
            nemo_exact_group_research::exact_person_groups_in_prepared_review,
        },
    };
    const TEXT: &str =
        "\u{feff}Éloïse Brumelle signe. Éloïse Brumelle répond. Éloïse Brumelle confirme.\r\n";
    const CHILD: &str = "PSEUDOCRAFT_S2_STORAGE_TEST_DIR";
    const RESTART_TEST: &str = "storage::exports::protocol::tests::s2_restart_restores_product_evidence_and_group_proposals_without_inference";

    if let Some(directory) = std::env::var_os(CHILD) {
        let directory = PathBuf::from(directory);
        let (case, revision, export): (String, String, String) =
            serde_json::from_slice(&fs::read(directory.join("fixture-ids.json")).unwrap()).unwrap();
        let store = open(&directory.join(DB));
        let (mut draft, saved, _) = store.reopen_review(&case, &revision, &export).unwrap();
        assert_eq!(
            saved.persisted_functional_availability(),
            ReviewEvidenceAvailability::Complete
        );
        assert_eq!(
            saved.persisted_functional_nominal_availability(),
            ReviewEvidenceAvailability::Complete
        );
        assert_eq!(draft.report().nemo_product_observations().len(), 3);
        assert_eq!(
            draft.report().c11_functional_nominal().observations().len(),
            3
        );
        let rebound =
            ReviewBasis::recapture_reopened(draft.report(), &saved, draft.text()).unwrap();
        assert_eq!(
            rebound.persisted_functional_nominal_availability(),
            ReviewEvidenceAvailability::Complete
        );
        let plan = store
            .prepare_reopened_review(&case, &revision, &mut draft)
            .unwrap();
        assert_eq!(plan.pending.len(), 3);
        let output = fs::read_to_string(directory.join("short-names.anon.txt")).unwrap();
        let restored = store
            .revision(&case, &revision)
            .unwrap()
            .dictionary
            .restore(&output);
        assert_eq!(restored.plain_text.as_bytes(), TEXT.as_bytes());
        fs::write(directory.join("restart-verified"), b"verified").unwrap();
        return;
    }

    struct Replay;
    impl InferenceEngine for Replay {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("S2 fixture must not call a model")
        }
        fn take_c11_functional_nominal(
            &mut self,
        ) -> anonym_core::inference::nominal_evidence::NominalEvidence {
            let text = TEXT.strip_prefix('\u{feff}').unwrap();
            let rows: Vec<_> = text.match_indices("Éloïse Brumelle").map(|(start, name)| {
                serde_json::json!({"start": start, "end": start + name.len(), "role": "full_name", "score": 0.9})
            }).collect();
            let seal: [u8; 32] = Sha256::digest(text).into();
            // The same strict serde type as a persisted fixture: no model.
            serde_json::from_value(serde_json::json!({"source_sha256": seal, "rows": rows}))
                .unwrap()
        }
        fn final_nemo_entities(
            &mut self,
            text: &str,
        ) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                evidence: Default::default(),
                entities: text
                    .match_indices("Éloïse Brumelle")
                    .map(|(start, name)| NemoEntity {
                        start,
                        end: start + name.len(),
                        label: "person_name".into(),
                        score: Some(0.91),
                        source: "fallback".into(),
                    })
                    .collect(),
            }))
        }
    }

    let root = tempfile::tempdir().unwrap();
    let database = root.path().join(DB);
    let source = root.path().join("short-names.txt");
    let output = root.path().join("short-names.anon.txt");
    let text = TEXT;
    fs::write(&source, text).unwrap();
    let mut store = open(&database);
    let case = store.create_case("Revue fictive").unwrap();
    let base = &case.active_revision;
    let mut draft = store
        .txt_inspection(&case.id, base)
        .unwrap()
        .inspect_txt(&source, &mut Replay)
        .unwrap();
    let basis = ReviewBasis::capture(draft.report()).unwrap();
    let plan = store
        .prepare_txt_review(&case.id, base, &mut draft)
        .unwrap();
    let initial =
        exact_person_groups_in_prepared_review(draft.text(), draft.report(), &plan).unwrap();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].members.len(), 3);
    assert!(initial[0].vetoes.is_empty());
    assert_eq!(draft.report().nemo_product_observations().len(), 3);
    let mut resolved = draft.report().clone();
    draft
        .resolve_safe_export_review(
            &mut resolved,
            &plan,
            &vec![ReviewDecision::Separate; plan.pending.len()],
        )
        .unwrap();
    *draft.report_mut() = resolved;
    let preview = store.preview_txt(&case.id, base, &mut draft).unwrap();
    assert!(!preview.text.contains("Brumelle"));
    draft
        .record_review(basis, Zeroizing::new("{\"synthetic\":true}".into()))
        .unwrap();
    let record = store.export_txt(&case.id, base, draft, &output).unwrap();
    assert_eq!(fs::read_to_string(&output).unwrap(), preview.text);
    drop(store);

    let store = open(&database);
    // Before the fix, reopened mappings retained the pending spans but lost
    // the product rows used to assess group eligibility.
    let historical = store.revision(&case.id, base).unwrap().dictionary;
    let (mut reopened, saved, _) = store
        .reopen_review(&case.id, &record.revision_id, &record.id)
        .unwrap();
    assert_eq!(
        saved.persisted_functional_availability(),
        ReviewEvidenceAvailability::Complete
    );
    assert_eq!(reopened.report().nemo_product_observations().len(), 3);
    let current = store
        .prepare_reopened_review(&case.id, &record.revision_id, &mut reopened)
        .unwrap();
    let groups =
        exact_person_groups_in_prepared_review(reopened.text(), reopened.report(), &current)
            .unwrap();
    assert_eq!(groups.len(), 1);
    use anonym_core::txt::nemo_exact_group_research::ExactPersonGroupVeto;
    // The exported document has populated the active dictionary. Its new,
    // legitimate candidate conflicts may change the suggestions, but not
    // the availability of the original native coordinates.
    assert_eq!(
        groups[0]
            .members
            .iter()
            .map(|member| member.span)
            .collect::<Vec<_>>(),
        initial[0]
            .members
            .iter()
            .map(|member| member.span)
            .collect::<Vec<_>>(),
    );
    assert!(groups[0].members.iter().all(|member| {
        !member
            .vetoes
            .contains(&ExactPersonGroupVeto::NonExactNativeRange)
    }));

    // At the same dictionary revision, the saved evidence yields identical
    // suggestions; replacing it with the legacy DTO reproduces the defect.
    let mut same = saved
        .restore(text.as_bytes(), &historical, &historical)
        .unwrap();
    let same_plan = historical
        .prepare_review(text.as_bytes(), &mut same)
        .unwrap();
    let same = exact_person_groups_in_prepared_review(reopened.text(), &same, &same_plan).unwrap();
    assert_eq!(same[0].members, initial[0].members);
    assert_eq!(same[0].vetoes, initial[0].vetoes);
    let old = saved.without_review_evidence_metadata().unwrap();
    let mut without = old
        .restore(text.as_bytes(), &historical, &historical)
        .unwrap();
    assert_eq!(
        without.identifier_reviews().len(),
        reopened.report().identifier_reviews().len()
    );
    assert!(without.nemo_product_observations().is_empty());
    let old_plan = historical
        .prepare_review(text.as_bytes(), &mut without)
        .unwrap();
    let old = exact_person_groups_in_prepared_review(reopened.text(), &without, &old_plan).unwrap();
    assert_eq!(old.len(), 1);
    assert!(
        old[0]
            .vetoes
            .contains(&ExactPersonGroupVeto::TooFewEligible)
    );
    assert!(old[0].members.iter().all(|member| {
        member
            .vetoes
            .contains(&ExactPersonGroupVeto::NonExactNativeRange)
    }));

    let restored = store
        .revision(&case.id, &record.revision_id)
        .unwrap()
        .dictionary
        .restore(&preview.text);
    assert_eq!(restored.plain_text.as_bytes(), text.as_bytes());
    fs::write(
        root.path().join("fixture-ids.json"),
        serde_json::to_vec(&(&case.id, &record.revision_id, &record.id)).unwrap(),
    )
    .unwrap();
    drop(store);
    assert!(!root.path().join("restart-verified").exists());

    let result = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", RESTART_TEST, "--nocapture"])
        .env(CHILD, root.path())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "S2 restart process failed: {} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
    );
    assert_eq!(
        fs::read(root.path().join("restart-verified")).unwrap(),
        b"verified"
    );
}

#[test]
fn historical_review_restarts_and_does_not_depend_on_the_original_or_public_copy_to_open() {
    let setup = Setup::new();
    let mut store = setup.store();
    let case = &setup.case_id;
    let base = &setup.old.revision_id;
    let source = setup.root.path().join(SOURCE);
    fs::write(&source, format!("\u{feff}Contact : {SECOND} — déjà.")).unwrap();
    let mut draft = setup.inspect(&store, &source);
    let basis = anonym_core::txt::ReviewBasis::capture(draft.report()).unwrap();
    let prepared = store.prepare_txt_review(case, base, &mut draft).unwrap();
    assert!(prepared.pending.is_empty());
    store.preview_txt(case, base, &mut draft).unwrap();
    draft
        .record_review(basis, Zeroizing::new("{\"example\":true}".into()))
        .unwrap();
    let target = setup.root.path().join(TARGET);
    let record = store.export_txt(case, base, draft, &target).unwrap();
    assert!(!store.has_review_snapshot(&setup.old.id).unwrap());
    assert!(matches!(
        store.reopen_review(case, &record.revision_id, &setup.old.id),
        Err(ExportError::OperationNotFound)
    ));
    let first_bytes = fs::read(&target).unwrap();
    drop(store);

    let mut store = setup.store();
    let (mut second, _, state) = store
        .reopen_review(case, &record.revision_id, &record.id)
        .unwrap();
    assert_eq!(&*state, "{\"example\":true}");
    assert_eq!(second.text(), format!("Contact : {SECOND} — déjà."));
    assert_ne!(second.operation_id(), record.id);
    store
        .prepare_reopened_review(case, &record.revision_id, &mut second)
        .unwrap();
    store
        .preview_txt(case, &record.revision_id, &mut second)
        .unwrap();
    let second_path = setup.root.path().join("reexport.txt");
    let new_record = store
        .export_txt(case, &record.revision_id, second, &second_path)
        .unwrap();
    assert_eq!(fs::read(&target).unwrap(), first_bytes);
    assert_eq!(fs::read(second_path).unwrap(), first_bytes);
    assert_ne!(new_record.id, record.id);

    // Reopening provides only the sealed text projection. A replaced/missing
    // original must still fail the native source proof before preview/export.
    fs::remove_file(&source).unwrap();
    let (mut draft, _, _) = store
        .reopen_review(case, &new_record.revision_id, &record.id)
        .unwrap();
    assert!(
        store
            .prepare_reopened_review(case, &new_record.revision_id, &mut draft)
            .is_ok()
    );
    assert!(
        store
            .preview_txt(case, &new_record.revision_id, &mut draft)
            .is_err()
    );
    let mut protected: Vec<u8> = store
        .connection
        .query_row(
            "SELECT protected FROM review_snapshots WHERE export_id = ?1",
            [&record.id],
            |r| r.get(0),
        )
        .unwrap();
    protected[0] ^= 0x80;
    store
        .connection
        .execute(
            "UPDATE review_snapshots SET protected = ?1 WHERE export_id = ?2",
            params![protected, record.id],
        )
        .unwrap();
    assert!(
        store
            .reopen_review(case, &new_record.revision_id, &record.id)
            .is_err()
    );
    assert!(store.export_record(&record.id).is_ok());
    assert!(store.verify_export(&record.id).is_ok());
    assert!(store.verify_export(&setup.old.id).is_ok());
}

#[test]
fn nemo_observations_survive_authenticated_review_resume_without_affecting_export() {
    use anonym_core::inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
        NemoProfile, nemo_evidence::NemoEvidence,
    };
    struct Replay(bool);
    impl InferenceEngine for Replay {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("must not run M8");
        }

        fn final_nemo_entities(
            &mut self,
            text: &str,
        ) -> Result<Option<NemoOutput>, InferenceError> {
            let city = "Lyon";
            let start = text.find(city).unwrap();
            let end = start + city.len();
            let evidence = if self.0 {
                serde_json::from_value(serde_json::json!({
                    "availability":"complete",
                    "observations":[{
                        "reference":{"detection_result_id":"r1","observation_id":"o1"},
                        "start":start,"end":end,"proposed_label":"city","effective_label":"city",
                        "native_score":0.92,"source":"initial_detector","source_instance":"gliner-pii-detector",
                        "route":"llm_validation","admission":"accepted","reason":"validator_keep","arbitration":"published"
                    }]
                })).unwrap()
            } else {
                NemoEvidence::Unavailable
            };
            Ok(Some(NemoOutput {
                profile: NemoProfile::LegalFr,
                llm_enabled: true,
                evidence,
                entities: vec![NemoEntity {
                    start,
                    end,
                    label: "city".into(),
                    source: "detector".into(),
                    score: Some(0.92),
                }],
            }))
        }
    }

    let setup = Setup::new();
    let mut store = setup.store();
    let case = &setup.case_id;
    let base = &setup.old.revision_id;
    let source = setup.root.path().join(SOURCE);
    let original = format!("\u{feff}Élodie écrit depuis Lyon. Contact : {SECOND}.\r\n");
    fs::write(&source, &original).unwrap();
    let mut public = Vec::new();
    let mut published = None;
    for enabled in [false, true] {
        let mut draft = store
            .txt_inspection(case, base)
            .unwrap()
            .inspect_txt(&source, &mut Replay(enabled))
            .unwrap();
        let basis = anonym_core::txt::ReviewBasis::capture(draft.report()).unwrap();
        let prepared = store.prepare_txt_review(case, base, &mut draft).unwrap();
        assert!(prepared.pending.is_empty());
        let preview = store.preview_txt(case, base, &mut draft).unwrap();
        assert!(!preview.text.contains(SECOND));
        if enabled {
            draft
                .record_review(basis, Zeroizing::new("{}".into()))
                .unwrap();
            let target = setup.root.path().join(TARGET);
            let record = store.export_txt(case, base, draft, &target).unwrap();
            assert!(store.has_review_snapshot(&record.id).unwrap());
            assert_eq!(fs::read(&target).unwrap(), preview.text.as_bytes());
            published = Some((record, target));
        }
        public.push(preview.text);
    }
    assert_eq!(public[0], public[1]);
    let (record, path) = published.unwrap();
    drop(store);
    let store = setup.store();
    let (reopened, _, _) = store
        .reopen_review(case, &record.revision_id, &record.id)
        .unwrap();
    let rows = reopened
        .report()
        .nemo_native_evidence()
        .observations()
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(&reopened.text()[rows[0].start..rows[0].end], "Lyon");
    let bytes = fs::read_to_string(path).unwrap();
    let dictionary = store
        .revision(case, &record.revision_id)
        .unwrap()
        .dictionary;
    assert_eq!(dictionary.restore(&bytes).plain_text, original);
}

#[test]
fn v2_preserves_existing_exports_and_records_snapshot_size_limit_without_blocking_export() {
    let setup = Setup::new();
    let mut store = setup.store();
    store
        .connection
        .execute_batch("DROP TABLE export_history_visibility; DROP TABLE review_snapshots; PRAGMA user_version = 2;")
        .unwrap();
    drop(store);
    store = setup.store();
    assert!(store.verify_export(&setup.old.id).is_ok());
    assert!(!store.has_review_snapshot(&setup.old.id).unwrap());
    assert!(!store.review_snapshot_too_large(&setup.old.id).unwrap());
    let mut draft = setup.inspect(&store, &setup.root.path().join(SOURCE));
    draft
        .record_review(
            anonym_core::txt::ReviewBasis::capture(draft.report()).unwrap(),
            Zeroizing::new("x".repeat(2 * 1024 * 1024 + 1)),
        )
        .unwrap();
    let record = store
        .export_txt(
            &setup.case_id,
            &setup.old.revision_id,
            draft,
            &setup.root.path().join(TARGET),
        )
        .unwrap();
    assert!(!store.has_review_snapshot(&record.id).unwrap());
    assert!(store.review_snapshot_too_large(&record.id).unwrap());
    assert!(store.verify_export(&record.id).is_ok());
    assert!(matches!(
        store.reopen_review(&setup.case_id, &record.revision_id, &record.id),
        Err(ExportError::OperationNotFound)
    ));
}

#[test]
fn export_history_visibility_migrates_persists_and_preserves_restoration() {
    let setup = Setup::new();
    let mut store = setup.store();
    store
        .connection
        .execute_batch("DROP TABLE export_history_visibility; PRAGMA user_version = 3;")
        .unwrap();
    drop(store);

    store = setup.store();
    let id = &setup.old.id;
    assert!(!store.export_record_with_history(id).unwrap().1);
    let other = store.create_case("Other synthetic case").unwrap();
    assert_eq!(
        store.set_export_history_hidden(&other.id, id, true),
        Err(ExportError::OperationNotFound)
    );

    // A missing artifact deliberately does not prevent changing this UI metadata.
    let target = &setup.old.document.destination_path;
    let moved = target.with_extension("test-moved");
    fs::rename(target, &moved).unwrap();
    store
        .set_export_history_hidden(&setup.case_id, id, true)
        .unwrap();
    assert!(!target.exists());
    fs::rename(moved, target).unwrap();
    drop(store);

    store = setup.store();
    let (record, hidden) = store.export_record_with_history(id).unwrap();
    assert!(hidden);
    let copy = String::from_utf8(setup.old_bytes.clone()).unwrap();
    assert_eq!(
        store
            .restore_pasted(&setup.case_id, &copy)
            .unwrap()
            .plain_text,
        FIRST
    );
    assert_eq!(record.revision_id, setup.old.revision_id);
    assert_eq!(store.list_exports(&setup.case_id).unwrap(), [id.as_str()]);
    setup.assert_history(&store);
    assert_eq!(
        store.set_export_history_hidden(&other.id, id, false),
        Err(ExportError::OperationNotFound)
    );
    store
        .set_export_history_hidden(&setup.case_id, id, false)
        .unwrap();
    drop(store);

    let store = setup.store();
    assert!(!store.export_record_with_history(id).unwrap().1);
    setup.assert_history(&store);
}

/// After a changed pseudonym, the copy saved before and the one saved after
/// both give the source back.
#[test]
fn a_changed_pseudonym_leaves_every_saved_copy_restorable() {
    use anonym_core::{
        inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
        txt::{MappingEdit, MappingTarget},
    };
    const NAME: &str = "Alice Monval";
    const SOURCE_TEXT: &str = "Alice Monval confirme.";
    struct Names;
    impl InferenceEngine for Names {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            let start = input.text.find(NAME).unwrap();
            Ok(vec![EntitySpan {
                start,
                end: start + NAME.len(),
                label: "person".into(),
                score: 0.99,
            }])
        }
    }
    let root = tempfile::tempdir().unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic mapping change").unwrap();
    let (case, base) = (case.id, case.active_revision);
    let source = root.path().join("source.txt");
    fs::write(&source, SOURCE_TEXT).unwrap();
    let mut draft = store
        .txt_inspection(&case, &base)
        .unwrap()
        .inspect_txt(&source, &mut Names)
        .unwrap();
    let basis = anonym_core::txt::ReviewBasis::capture(draft.report()).unwrap();
    store.prepare_txt_review(&case, &base, &mut draft).unwrap();
    store.preview_txt(&case, &base, &mut draft).unwrap();
    draft
        .record_review(basis, Zeroizing::new("{}".into()))
        .unwrap();
    let first = root.path().join("first.txt");
    let saved = store.export_txt(&case, &base, draft, &first).unwrap();
    let head = saved.revision_id;

    let (mut draft, _, _) = store.reopen_review(&case, &head, &saved.id).unwrap();
    let plan = store
        .prepare_reopened_review(&case, &head, &mut draft)
        .unwrap();
    let anchor = draft.report().entities[0].span();
    let mut report = draft.report().clone();
    draft
        .resolve_safe_export_review(
            &mut report,
            &plan,
            &vec![ReviewDecision::Automatic; plan.pending.len()],
        )
        .unwrap();
    report
        .apply_mapping(
            &plan,
            &[MappingEdit {
                span: anchor,
                target: MappingTarget::Replacement {
                    anchor,
                    generation: 1,
                    alias: Some("Thaïs Rivecourt".into()),
                },
            }],
        )
        .unwrap();
    *draft.report_mut() = report;
    let second = root.path().join("second.txt");
    let changed = store.export_txt(&case, &head, draft, &second).unwrap();
    assert_ne!(changed.revision_id, head);
    let old = fs::read_to_string(&first).unwrap();
    let new = fs::read_to_string(&second).unwrap();
    assert!(new.contains("Thaïs Rivecourt") && old != new);
    for copy in [&old, &new] {
        let restored = store.restore_pasted(&case, copy).unwrap();
        assert_eq!(restored.plain_text, SOURCE_TEXT);
    }
    // Edited, the earlier copy still finds its pseudonym in the current one.
    let edited = format!("{old} Merci.");
    assert_eq!(
        store.restore_pasted(&case, &edited).unwrap().plain_text,
        format!("{SOURCE_TEXT} Merci.")
    );
}

const PREVIOUS: &[u8] = b"an unrelated file the user agreed to lose";

fn replace(setup: &Setup, store: &mut Store, target: &Path) -> Result<ExportRecord, ExportError> {
    let head = store.case(&setup.case_id).unwrap().active_revision;
    let mut draft = store
        .txt_inspection(&setup.case_id, &head)
        .unwrap()
        .inspect_txt(&setup.root.path().join(SOURCE), &mut Fixture)
        .unwrap();
    draft.confirm_replacement(target)?;
    store.export_txt(&setup.case_id, &head, draft, target)
}

#[test]
fn a_confirmed_file_is_replaced_and_the_copy_it_held_is_marked() {
    let setup = Setup::new();
    let mut store = setup.store();
    let target = setup.old.document.destination_path.clone();
    assert!(store.replaced_exports(&setup.case_id).unwrap().is_empty());
    std::thread::sleep(std::time::Duration::from_millis(5));
    let record = replace(&setup, &mut store, &target).unwrap();
    assert_eq!(record.state, ExportState::Published);
    assert_eq!(record.document.statistics[REPLACED], 1);
    let bytes = fs::read(&target).unwrap();
    assert_ne!(bytes, setup.old_bytes);
    store.verify_export(&record.id).unwrap();
    // The old copy restores exactly, and none of its actions reaches the new file.
    assert_eq!(
        store.replaced_exports(&setup.case_id).unwrap(),
        BTreeMap::from([(setup.old.id.clone(), Some(record.id.clone()))])
    );
    assert!(store.verify_export(&setup.old.id).is_err());
    let dictionary = store.open_case(&setup.case_id).unwrap().revision.dictionary;
    assert_eq!(
        dictionary
            .restore(std::str::from_utf8(&setup.old_bytes).unwrap())
            .plain_text,
        FIRST
    );
    assert!(store.recover_exports().unwrap().is_empty());
    assert_eq!(fs::read(&target).unwrap(), bytes);
}

#[test]
fn every_earlier_version_of_a_file_is_linked_to_the_current_one() {
    let setup = Setup::new();
    let mut store = setup.store();
    let target = setup.old.document.destination_path.clone();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let second = replace(&setup, &mut store, &target).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let third = replace(&setup, &mut store, &target).unwrap();
    let current = Some(third.id);
    assert_eq!(
        store.replaced_exports(&setup.case_id).unwrap(),
        BTreeMap::from([
            (setup.old.id.clone(), current.clone()),
            (second.id, current),
        ])
    );
}

#[test]
fn nothing_is_written_over_without_consent_or_over_a_protected_file() {
    let setup = Setup::new();
    let mut store = setup.store();
    let root = setup.root.path();
    let target = root.join(TARGET);
    let head = setup.old.revision_id.clone();
    fs::write(&target, PREVIOUS).unwrap();
    let untouched = |store: &Store| {
        assert_eq!(store.case(&setup.case_id).unwrap().active_revision, head);
        assert_eq!(store.list_exports(&setup.case_id).unwrap().len(), 1);
    };
    assert!(matches!(
        export(&mut store, &setup.case_id, &head, root),
        Err(ExportError::DestinationOccupied)
    ));
    assert_eq!(fs::read(&target).unwrap(), PREVIOUS);
    untouched(&store);

    // Changed since the consent: asked again.
    let mut draft = setup.inspect(&store, &root.join(SOURCE));
    draft.confirm_replacement(&target).unwrap();
    fs::write(&target, b"saved again by another program").unwrap();
    assert!(matches!(
        store.export_txt(&setup.case_id, &head, draft, &target),
        Err(ExportError::File(files::Error::DestinationChanged))
    ));
    assert_eq!(
        fs::read(&target).unwrap(),
        b"saved again by another program"
    );
    untouched(&store);

    // The current original and one imported earlier, under any name.
    let link = root.join("link.txt");
    fs::hard_link(root.join("first.txt"), &link).unwrap();
    let renamed = root.join("moved.txt");
    for original in [
        root.join(SOURCE),
        root.join("first.txt"),
        root.join(".").join("first.txt"),
        link,
    ] {
        assert!(matches!(
            replace(&setup, &mut store, &original),
            Err(ExportError::File(files::Error::OriginalDestination))
        ));
    }
    fs::rename(root.join("first.txt"), &renamed).unwrap();
    assert!(matches!(
        replace(&setup, &mut store, &renamed),
        Err(ExportError::File(files::Error::OriginalDestination))
    ));
    assert_eq!(fs::read(&renamed).unwrap(), FIRST.as_bytes());
    untouched(&store);

    let mut permissions = fs::metadata(&target).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&target, permissions).unwrap();
    assert!(replace(&setup, &mut store, &target).is_err());
    untouched(&store);
    let folder = root.join("folder.txt");
    fs::create_dir(&folder).unwrap();
    assert!(replace(&setup, &mut store, &folder).is_err());
    untouched(&store);
}

#[test]
fn an_interrupted_replacement_leaves_one_whole_file() {
    use Boundary::*;
    use ExportState::{Aborted, Attention};
    for (boundary, expected) in [
        (BeforeTransaction, None),
        (InTransaction, None),
        (Committed, Some(Aborted)),
        (Created, Some(Attention)),
        (Writing, Some(Aborted)),
        (Written, Some(Aborted)),
        (Ready, Some(Aborted)),
        (BeforePublish, Some(Aborted)),
        (Published, Some(ExportState::Published)),
        (BeforeSuccess, Some(ExportState::Published)),
    ] {
        let setup = Setup::new();
        let target = setup.root.path().join(TARGET);
        fs::write(&target, PREVIOUS).unwrap();
        setup.crash(boundary);
        let mut store = setup.store();
        let published = expected == Some(ExportState::Published);
        let whole = |store: &Store| {
            if published {
                setup.assert_export(store, &setup.extra(store).unwrap());
            } else {
                assert_eq!(fs::read(&target).unwrap(), PREVIOUS);
            }
        };
        whole(&store);
        let results = store.recover_exports().unwrap();
        assert_eq!(results.len(), usize::from(expected.is_some()));
        if let Some(expected) = expected {
            assert_eq!(results[0].outcome, Ok(expected));
        }
        whole(&store);
        if expected == Some(Aborted) {
            assert!(fs::read_dir(setup.root.path()).unwrap().all(|entry| {
                !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            }));
        }
        setup.assert_history(&store);
    }
}

/// A process being started by another thread holds a copy of every descriptor
/// for a moment: a lock just released must be free all the same.
#[cfg(target_os = "linux")]
#[test]
fn a_released_lock_is_free_while_other_threads_start_processes() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let starter = std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            Command::new("true").status().unwrap();
        }
    });
    let busy = (0..20_000)
        .filter(|_| super::export_lock(&path).is_err())
        .count();
    stop.store(true, Ordering::Relaxed);
    starter.join().unwrap();
    assert_eq!(busy, 0);
}

#[test]
fn each_analysis_keeps_its_model_and_an_older_one_keeps_none() {
    use anonym_core::{
        inference::{
            Detector, EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity,
            NemoOutput, NemoProfile,
        },
        txt::{ReviewBasis, ReviewDecision},
    };
    const TEXT: &str = "Éloïse Brumelle signe le procès-verbal.\n";
    struct Replay(Option<Detector>);
    impl InferenceEngine for Replay {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("no model is called")
        }
        fn detector(&self) -> Option<Detector> {
            self.0.clone()
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(Some(NemoOutput {
                profile: NemoProfile::Reference,
                llm_enabled: false,
                evidence: Default::default(),
                entities: vec![NemoEntity {
                    start: 0,
                    end: "Éloïse Brumelle".len(),
                    label: "person_name".into(),
                    score: Some(0.91),
                    source: "fallback".into(),
                }],
            }))
        }
    }
    let model = Detector {
        model: "atelier/modele".into(),
        variant: "essai".into(),
        revision: "0".repeat(40),
    };
    // An engine which names no model writes what was written before the field.
    for detector in [Some(model), None] {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join(DB);
        let source = root.path().join("proces-verbal.txt");
        let output = root.path().join("proces-verbal.anon.txt");
        fs::write(&source, TEXT).unwrap();
        let mut store = open(&database);
        let case = store.create_case("Revue fictive").unwrap();
        let base = &case.active_revision;
        let mut draft = store
            .txt_inspection(&case.id, base)
            .unwrap()
            .inspect_txt(&source, &mut Replay(detector.clone()))
            .unwrap();
        assert_eq!(draft.report().detector(), detector.as_ref());
        let basis = ReviewBasis::capture(draft.report()).unwrap();
        let written = serde_json::to_value(&basis).unwrap();
        assert_eq!(written.get("detector").is_some(), detector.is_some());
        let plan = store
            .prepare_txt_review(&case.id, base, &mut draft)
            .unwrap();
        let mut resolved = draft.report().clone();
        draft
            .resolve_safe_export_review(
                &mut resolved,
                &plan,
                &vec![ReviewDecision::Automatic; plan.pending.len()],
            )
            .unwrap();
        *draft.report_mut() = resolved;
        store.preview_txt(&case.id, base, &mut draft).unwrap();
        draft
            .record_review(basis, Zeroizing::new("{}".into()))
            .unwrap();
        let first = store.export_txt(&case.id, base, draft, &output).unwrap();
        assert_eq!(first.document.detector, detector);
        drop(store);

        // Read again, corrected and saved again without any new analysis.
        let mut store = open(&database);
        let revision = first.revision_id.clone();
        let (mut draft, saved, _) = store.reopen_review(&case.id, &revision, &first.id).unwrap();
        assert_eq!(draft.report().detector(), detector.as_ref());
        let basis = ReviewBasis::recapture_reopened(draft.report(), &saved, draft.text()).unwrap();
        let plan = store
            .prepare_reopened_review(&case.id, &revision, &mut draft)
            .unwrap();
        let mut resolved = draft.report().clone();
        draft
            .resolve_safe_export_review(
                &mut resolved,
                &plan,
                &vec![ReviewDecision::Separate; plan.pending.len()],
            )
            .unwrap();
        *draft.report_mut() = resolved;
        store.preview_txt(&case.id, &revision, &mut draft).unwrap();
        draft
            .record_review(basis, Zeroizing::new("{}".into()))
            .unwrap();
        let corrected = root.path().join("proces-verbal.corrige.txt");
        let second = store
            .export_txt(&case.id, &revision, draft, &corrected)
            .unwrap();
        assert_eq!(second.document.detector, detector);
        let text = fs::read_to_string(&corrected).unwrap();
        let restored = store
            .revision(&case.id, &second.revision_id)
            .unwrap()
            .dictionary
            .restore(&text);
        assert_eq!(restored.plain_text, TEXT);
    }
}
