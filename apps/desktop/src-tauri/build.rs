fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "get_backend_info",
            "list_sessions",
            "anonymize_file",
            "deanonymize_text",
            "delete_session",
            "reveal_in_folder",
            "copy_file_to_clipboard",
            "copy_text_to_clipboard",
        ]),
    ))
    .expect("valid PseudoCraft Tauri configuration");
}
