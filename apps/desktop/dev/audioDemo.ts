/** An invented recording: nothing here comes from a real one. */
import type { AudioBackend, AudioStatus, Transcript } from "../src/audio/types";

export const demoTranscript: Transcript = {
  id: 1,
  durationMs: 96_000,
  paragraphs: [
    { startMs: 1_000, endMs: 9_000, voice: 1, uncertain: false,
      text: "Bonjour Madame Aubrac, je suis Maître Delorme. Nous allons reprendre le bail de l’atelier." },
    { startMs: 9_800, endMs: 21_000, voice: 2, uncertain: false,
      text: "Bonjour Maître. Il a été signé en mars deux mille vingt-deux avec la société des Tanneurs." },
    { startMs: 22_000, endMs: 27_000, voice: 2, uncertain: false, text: null },
    { startMs: 28_000, endMs: 41_000, voice: 1, uncertain: true,
      text: "Très bien. Et le loyer, vous le versez toujours à Monsieur Kervran ?" },
    { startMs: 42_000, endMs: 52_000, voice: null, uncertain: true,
      text: "Oui, huit cent cinquante euros par mois." },
  ],
};

export const idle: AudioStatus = { caseId: "a", here: null, running: null, readyElsewhere: [] };

/** A backend which answers `status` as told; every call is recorded. */
export function demoAudio(status: () => AudioStatus, calls: string[] = []): AudioBackend {
  const call = <T,>(name: string, value: T) => { calls.push(name); return Promise.resolve(value); };
  return {
    status: () => Promise.resolve(status()),
    knownNames: () => call("knownNames", ["Aubrac", "Delorme"]),
    start: (caseId, names) => call(`start ${caseId} ${names.join("|")}`, undefined),
    transcript: (caseId) => call(`transcript ${caseId}`, demoTranscript),
    play: () => call("play", new ArrayBuffer(3200)),
    cancel: () => call("cancel", undefined),
    discard: (caseId) => call(`discard ${caseId}`, undefined),
    onChange: () => Promise.resolve(() => {}),
  };
}
