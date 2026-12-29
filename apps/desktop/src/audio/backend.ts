import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AudioBackend } from "./types";

export const nativeAudio: AudioBackend = {
  status: () => invoke("audio_status"),
  knownNames: (caseId) => invoke("audio_known_names", { caseId }),
  start: (caseId, names) => invoke("start_audio_transcription", { caseId, names }),
  transcript: (caseId) => invoke("audio_transcript", { caseId }),
  play: (caseId, startMs, endMs) => invoke("play_audio", { caseId, startMs, endMs }),
  cancel: () => invoke("cancel_audio_transcription"),
  discard: (caseId) => invoke("discard_audio", { caseId }),
  onChange: (handler) => listen("audio-changed", () => handler()),
};
