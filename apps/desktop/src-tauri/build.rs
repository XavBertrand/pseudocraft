fn main() {
    tauri_build::try_build(audio(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(commands(&[
            "get_backend_info",
            "get_theme",
            "set_theme",
            "list_sessions",
            "anonymize_file",
            "deanonymize_text",
            "pick_word_restore",
            "set_word_drop",
            "open_held_word",
            "save_word_restore",
            "reveal_word_restore",
            "delete_session",
            "reveal_in_folder",
            "copy_file_to_clipboard",
            "copy_text_to_clipboard",
            "get_model_status",
            "download_models",
            "set_model_preferences",
            "import_model_pack",
            "get_model_installation",
            "install_models",
            "cancel_model_installation",
            "import_models_folder",
            "pick_document",
            "cancel_document_import",
            "get_ocr_preview_page",
            "close_ocr_preview",
            "approve_ocr_review",
            "get_txt_review",
            "approve_txt_review",
            "decide_txt_names",
            "preview_hidden_passage",
            "preview_left_value",
            "advise_txt_review",
            "start_txt_assistance",
            "poll_txt_assistance",
            "cancel_txt_assistance",
            "suggest_mapping_alias",
            "suggest_group_alias",
            "confirm_candidate_group",
            "confirm_draft_identity_group",
            "resume_txt_review",
            "cancel_txt_review",
            "save_txt_review_diagnostic",
            "export_txt",
            "initialize_cases",
            "create_case",
            "open_case",
            "rename_case",
            "delete_case",
            "case_history",
            "reopen_case_mappings",
            "verify_case_export",
            "set_experimental_export_history_hidden",
        ])),
    )))
    .expect("valid PseudoCraft Tauri configuration");
}

// Recordings are declared only with the audio feature, so that a build without
// it is unchanged.
fn with_audio() -> bool {
    std::env::var_os("CARGO_FEATURE_AUDIO").is_some()
}

fn commands(base: &[&'static str]) -> &'static [&'static str] {
    let mut all = base.to_vec();
    if with_audio() {
        all.extend([
            "audio_status",
            "audio_known_names",
            "start_audio_transcription",
            "audio_transcript",
            "prepare_listening",
            "play_audio",
            "stop_listening",
            "close_listening",
            "cancel_audio_transcription",
            "discard_audio",
        ]);
    }
    all.leak()
}

fn audio(attributes: tauri_build::Attributes) -> tauri_build::Attributes {
    if with_audio() {
        attributes.capabilities_path_pattern("./capabilities*/**/*")
    } else {
        attributes
    }
}
