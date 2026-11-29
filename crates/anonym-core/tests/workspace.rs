use anonym_core::{FileKind, MockWorkspaceService, ServiceError, WorkspaceService};
use serde::Deserialize;
use time::UtcOffset;

#[derive(Deserialize)]
struct Case {
    session_id: String,
    input: String,
    plain_text: String,
    restored_count: usize,
}

#[test]
fn listed_synthetic_sessions_and_wire_format() {
    let service = MockWorkspaceService::default();
    let sessions = service.list_sessions();
    assert_eq!(
        sessions
            .iter()
            .map(|s| s.original_filename.as_str())
            .collect::<Vec<_>>(),
        ["Contrat_Client.docx", "Budget_2026.xlsx", "Prez_Comex.pptx"]
    );
    assert_eq!(
        serde_json::to_value(&sessions[0]).unwrap()["file_kind"],
        "docx"
    );
    assert!(
        sessions
            .iter()
            .all(|s| s.created_at.offset() == UtcOffset::UTC)
    );
    assert_eq!(
        serde_json::to_value(ServiceError::SessionNotFound).unwrap(),
        "session_not_found"
    );
}

#[test]
fn shared_restoration_cases() {
    let service = MockWorkspaceService::default();
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../../tests/fixtures/restoration.json")).unwrap();
    for case in cases {
        let actual = service.deanonymize(&case.session_id, &case.input).unwrap();
        assert_eq!(actual.plain_text, case.plain_text);
        assert_eq!(actual.restored_count, case.restored_count);
        assert_eq!(
            actual.segments.iter().filter(|s| s.is_restored).count(),
            case.restored_count
        );
        assert!(
            actual
                .segments
                .iter()
                .all(|s| s.is_restored == s.original_pseudonym.is_some())
        );
        assert_eq!(
            actual
                .segments
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>(),
            actual.plain_text
        );
    }
}

#[test]
fn creates_and_deletes_sessions_without_using_input_content() {
    let mut service = MockWorkspaceService::default();
    let created = service.process_mock_file("Données privées.TXT").unwrap();
    assert_eq!(created.file_kind, FileKind::Txt);
    assert_eq!(created.created_at.offset(), UtcOffset::UTC);
    assert_eq!(
        serde_json::to_value(&service.list_sessions()[1]).unwrap()["created_at"],
        "2026-11-28T10:30:00Z"
    );
    assert_eq!(service.list_sessions()[0], created);
    let (name, content) = service.synthetic_artifact(&created.id).unwrap();
    assert!(name.starts_with("DEMONSTRATION-"));
    assert!(content.starts_with("Mode démonstration"));
    assert!(!content.contains("Données privées"));
    assert_eq!(
        service.process_mock_file("Archive.pdf"),
        Err(ServiceError::UnsupportedFile)
    );
    assert_eq!(
        service.process_mock_file("dossier/input.txt"),
        Err(ServiceError::InvalidSelection)
    );
    service.delete_session(&created.id).unwrap();
    for id in [&created.id, &"unknown".to_owned()] {
        assert_eq!(
            service.deanonymize(id, ""),
            Err(ServiceError::SessionNotFound)
        );
        assert_eq!(
            service.delete_session(id),
            Err(ServiceError::SessionNotFound)
        );
        assert_eq!(
            service.synthetic_artifact(id),
            Err(ServiceError::SessionNotFound)
        );
    }
    assert_eq!(service.list_sessions().len(), 3);
}
