//! Commands of "Écrire à l'IA". Nothing of the typed text is logged, stored or
//! put in an error.
use super::Error;
#[cfg(feature = "names-dictionary")]
use super::Selection;
use super::State;
use std::sync::atomic::Ordering;
#[cfg(feature = "names-dictionary")]
use tauri::{AppHandle, Window};

#[cfg(feature = "names-dictionary")]
use super::{
    exclusive,
    import_document::Job,
    nemo_engine,
    nemo_engine::InspectRoute,
    workspace::{ReviewEdits, message::Prepared},
};

/// The sentence for the AI: the one the screen shows above the message.
#[cfg(any(test, feature = "names-dictionary"))]
const HEADER_FR: &str = "Les noms ont été remplacés. Reprends-les exactement, sans les modifier.";
#[cfg(any(test, feature = "names-dictionary"))]
const HEADER_EN: &str = "Names have been replaced. Reuse them exactly, without changing them.";

#[cfg(any(test, feature = "names-dictionary"))]
fn with_header(text: &str, language: Option<&str>) -> Result<String, Error> {
    Ok(match language {
        None => text.to_owned(),
        Some("fr") => format!("{HEADER_FR}\n\n{text}"),
        Some("en") => format!("{HEADER_EN}\n\n{text}"),
        Some(_) => return Err(Error::OperationUnavailable),
    })
}

#[cfg(feature = "names-dictionary")]
#[tauri::command]
pub(super) async fn prepare_message(
    app: AppHandle,
    window: Window,
    selection: Selection,
    text: String,
    answers: Vec<anonym_service::MessageAnswer>,
) -> Result<Prepared, Error> {
    let text = zeroize::Zeroizing::new(text);
    exclusive(app, move |state| {
        let preferences = state.model_preferences();
        if !preferences.uses_names() {
            return Err(Error::OperationUnavailable);
        }
        if state
            .ocr
            .lock()
            .map_err(|_| Error::ProcessingFailed)?
            .is_some()
        {
            return Err(Error::ReviewPending);
        }
        let (inspection, message) = {
            let mut workspace = state.workspace()?;
            workspace.discard_message(&selection)?;
            let inspection = workspace.import_revision(&selection)?;
            let message =
                workspace.message_text(&selection, inspection.revision_id(), &text, &answers)?;
            (inspection, message)
        };
        let revision = inspection.revision_id().to_owned();
        let mut job = Job::start(state, &selection)?;
        let draft = nemo_engine::inspect(state, &window, Some(&job), &revision, |model, route| {
            if route != InspectRoute::Names {
                return Err(anonym_core::txt::TxtError::StaleReport.into());
            }
            inspection.inspect_message(&message, model)
        })?;
        job.finish()?;
        state
            .workspace()?
            .begin_message(&selection, revision, draft, message)
    })
    .await
}

#[cfg(not(feature = "names-dictionary"))]
#[tauri::command]
pub(super) async fn prepare_message() -> Result<(), Error> {
    Err(Error::OperationUnavailable)
}

#[cfg(feature = "names-dictionary")]
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub(super) async fn copy_message(
    app: AppHandle,
    window: Window,
    selection: Selection,
    token: String,
    edits: ReviewEdits,
    left: std::collections::BTreeSet<String>,
    stamp: String,
    header: Option<String>,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        // Refused before anything is saved.
        with_header("", header.as_deref())?;
        let body = state
            .workspace()?
            .copy_message(&selection, &token, edits, &left, &stamp)?;
        let text = zeroize::Zeroizing::new(with_header(&body, header.as_deref())?);
        super::copy_text(&window, &text)
    })
    .await
}

#[cfg(not(feature = "names-dictionary"))]
#[tauri::command]
pub(super) async fn copy_message() -> Result<(), Error> {
    Err(Error::OperationUnavailable)
}

/// While on, closing the window says that the message is lost.
#[tauri::command]
pub(super) fn set_message_unsaved(state: tauri::State<'_, State>, unsaved: bool) {
    state.message_unsaved.store(unsaved, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sentence_for_the_ai_is_the_one_of_the_screen() {
        let screen = include_str!("../../../src/lib/textesMessage.ts");
        for sentence in [HEADER_FR, HEADER_EN] {
            assert!(screen.contains(&format!("header: \"{sentence}\"")));
        }
        assert_eq!(with_header("a", None).unwrap(), "a");
        assert_eq!(
            with_header("a", Some("fr")).unwrap(),
            format!("{HEADER_FR}\n\na")
        );
        assert!(with_header("a", Some("de")).is_err());
    }
}
