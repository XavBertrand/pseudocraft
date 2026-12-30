//! What the window of the application as built may call: declaring a command and
//! writing its capability is not enough, the configuration must also list it.

const RECORDING_COMMANDS: [&str; 12] = [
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
    "accept_audio",
    "edit_transcript",
];

fn allowed(commands: &[&str]) -> Vec<bool> {
    let mut context: tauri::Context<tauri::Wry> = tauri::generate_context!();
    let authority = context.runtime_authority_mut();
    commands
        .iter()
        .map(|command| {
            authority
                .resolve_access(command, "main", "main", &tauri::ipc::Origin::Local)
                .is_some()
        })
        .collect()
}

#[test]
fn the_window_may_call_the_commands_of_the_workspace_and_no_unknown_one() {
    assert_eq!(
        allowed(&["get_backend_info", "pick_document", "no_such_command"]),
        [true, true, false]
    );
}

#[cfg(feature = "audio")]
#[test]
fn the_window_may_call_every_audio_command() {
    for (command, allowed) in RECORDING_COMMANDS.iter().zip(allowed(&RECORDING_COMMANDS)) {
        assert!(allowed, "{command} is refused");
    }
}

#[cfg(not(feature = "audio"))]
#[test]
fn without_recordings_the_window_may_call_no_audio_command() {
    for (command, allowed) in RECORDING_COMMANDS.iter().zip(allowed(&RECORDING_COMMANDS)) {
        assert!(!allowed, "{command} is allowed");
    }
}
