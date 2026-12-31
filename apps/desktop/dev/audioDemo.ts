/** An invented recording: nothing here comes from a real one. */
import type { AudioBackend, AudioStatus, Transcript } from "../src/audio/types";

/** Words spread evenly over their paragraph, as the engine would time them. */
function timed(paragraphs: Omit<Transcript["paragraphs"][number], "words">[]): Transcript["paragraphs"] {
  return paragraphs.map((paragraph) => {
    const spoken = paragraph.text?.split(" ") ?? [];
    const step = (paragraph.endMs - paragraph.startMs) / Math.max(1, spoken.length);
    return { ...paragraph, words: spoken.map((text, i) => ({ startMs: Math.round(paragraph.startMs + i * step), text })) };
  });
}

export const demoTranscript: Transcript = {
  id: 1,
  durationMs: 96_000,
  paragraphs: timed([
    { startMs: 1_000, endMs: 9_000, voice: 1, uncertain: false,
      text: "Bonjour Madame Aubrac, je suis Maître Delorme. Nous allons reprendre le bail de l’atelier." },
    { startMs: 9_800, endMs: 21_000, voice: 2, uncertain: false,
      text: "Bonjour Maître. Il a été signé en mars deux mille vingt-deux avec la société des Tanneurs." },
    { startMs: 22_000, endMs: 27_000, voice: 2, uncertain: false, text: null },
    { startMs: 28_000, endMs: 41_000, voice: 1, uncertain: true,
      text: "Très bien. Et le loyer, vous le versez toujours à Monsieur Kervran ?" },
    { startMs: 42_000, endMs: 52_000, voice: null, uncertain: true,
      text: "Oui, huit cent cinquante euros par mois." },
  ]),
};

/** A long invented one, to measure typing and scrolling. */
export function longTranscript(count: number): Transcript {
  const paragraphs = Array.from({ length: count }, (_, i) => ({
    ...demoTranscript.paragraphs[i % demoTranscript.paragraphs.length],
    startMs: i * 4_500, endMs: i * 4_500 + 4_000,
  }));
  return { id: 2, durationMs: count * 4_500, paragraphs };
}

export const idle: AudioStatus = { caseId: "a", here: null, running: null, readyElsewhere: [] };

/** A backend which answers `status` as told; every call is recorded. */
export function demoAudio(status: () => AudioStatus, calls: string[] = [], transcript = demoTranscript): AudioBackend {
  const call = <T,>(name: string, value: T) => { calls.push(name); return Promise.resolve(value); };
  return {
    status: () => Promise.resolve(status()),
    install: () => call("install", undefined),
    cancelInstall: () => call("cancelInstall", undefined),
    knownNames: () => call("knownNames", ["Aubrac", "Delorme"]),
    start: (caseId, names) => call(`start ${caseId} ${names.join("|")}`, undefined),
    transcript: (caseId) => call(`transcript ${caseId}`, transcript),
    prepare: (caseId) => call(`prepare ${caseId}`, undefined),
    play: (_, startMs, endMs) => call(`play ${startMs} ${endMs}`, new ArrayBuffer(Math.min(endMs - startMs, 120_000) * 32)),
    stopListening: () => call("stopListening", undefined),
    closeListening: () => call("closeListening", undefined),
    cancel: () => call("cancel", undefined),
    discard: (caseId) => call(`discard ${caseId}`, undefined),
    edit: (caseId, token) => call(`edit ${caseId} ${token}`, { id: transcript.id, recording: "present" as const }),
    accept: (caseId, id, paragraphs, names, previous) => call(`accept ${caseId} ${id} ${paragraphs.length} ${Object.values(names).join("|")}${previous ? ` replacing ${previous.token}` : ""}`,
      { token: "t", filename: "entretien.m4a", format: "audio" as const, text: "", entities: [], selection: { caseId, generation: 1 }, revisionId: "r", outputDirectory: null }) as never,
    onChange: () => Promise.resolve(() => {}),
  };
}
