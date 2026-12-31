import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AudioBackend } from "./types";

export const nativeAudio: AudioBackend = {
  status: () => invoke("audio_status"),
  install: () => invoke("install_models"),
  cancelInstall: () => invoke("cancel_model_installation"),
  knownNames: (caseId) => invoke("audio_known_names", { caseId }),
  start: (caseId, names) => invoke("start_audio_transcription", { caseId, names }),
  transcript: (caseId) => invoke("audio_transcript", { caseId }),
  prepare: (caseId) => invoke("prepare_listening", { caseId }),
  play: (caseId, startMs, endMs) => invoke("play_audio", { caseId, startMs, endMs }),
  stopListening: () => invoke("stop_listening"),
  closeListening: () => invoke("close_listening"),
  cancel: () => invoke("cancel_audio_transcription"),
  discard: (caseId) => invoke("discard_audio", { caseId }),
  accept: (caseId, id, paragraphs, names, previous) => invoke("accept_audio", { caseId, id, paragraphs, names, previous }),
  edit: (caseId, token) => invoke("edit_transcript", { caseId, token }),
  onChange: (handler) => listen("audio-changed", () => handler()),
};
