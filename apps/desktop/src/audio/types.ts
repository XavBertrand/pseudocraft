import type { CaseReview } from "../types/workspace";

export type AudioStage = "decoding" | "voices" | "words";

export type AudioStatus = {
  caseId: string | null;
  here: { kind: "chosen"; install?: number } | { kind: "ready"; id: number } | { kind: "refused"; code: string; message: string } | null;
  running: {
    here: boolean; caseName: string; stage: AudioStage | null;
    doneMs: number; totalMs: number; elapsedMs: number; stageElapsedMs: number;
  } | null;
  readyElsewhere: string[];
  /** The installation of models in progress. */
  installing?: { received: number; total: number };
  /** A review is open: the transcript waits behind it. */
  reviewing?: boolean;
};

/** One paragraph as the user left it. */
export type AcceptedParagraph = { startMs: number; voice: number | null; text: string | null };

export type Paragraph = {
  startMs: number; endMs: number;
  /** `null`: nobody in particular. */
  voice: number | null;
  /** `null`: speech nobody wrote down. */
  text: string | null;
  uncertain: boolean;
  /** When each word starts, to cut the paragraph where the user says. */
  /** A doubtful word lists the voices it could be; 0 is one without a number. */
  words: { startMs: number; text: string; between?: number[] }[];
  /** Words which look like an expected name written otherwise. */
  spellings?: { start: number; end: number; name: string; certain: boolean }[];
};

export type Transcript = {
  id: number; durationMs: number; paragraphs: Paragraph[];
  /** Voice names already given, of a transcript read back. */
  names?: Record<number, string>;
};

/** A transcript reopened from the names review. */
export type Reopened = { id: number; recording: "present" | "missing" | "changed" };

export interface AudioBackend {
  status(): Promise<AudioStatus>;
  /** The one installation of the application: everything which is missing. */
  install(): Promise<void>;
  cancelInstall(): Promise<void>;
  knownNames(caseId: string): Promise<string[]>;
  start(caseId: string, names: string[]): Promise<void>;
  transcript(caseId: string): Promise<Transcript>;
  /** Decode the sound ahead of the first listening. */
  prepare(caseId: string): Promise<void>;
  /** 16-bit samples, mono, at 16 kHz: from `startMs`, at most two minutes. */
  play(caseId: string, startMs: number, endMs: number): Promise<ArrayBuffer>;
  /** End the decoding in progress. */
  stopListening(): Promise<void>;
  /** The reading is closed: forget the sound. */
  closeListening(): Promise<void>;
  cancel(): Promise<void>;
  discard(caseId: string): Promise<void>;
  /** The single action: the usual review by name opens on what is accepted. */
  /** With `previous`, the open review is replaced, its choices carried. */
  accept(caseId: string, id: number, paragraphs: AcceptedParagraph[], names: Record<number, string>,
    previous?: { token: string; decisions: unknown[] }): Promise<CaseReview>;
  edit(caseId: string, token: string): Promise<Reopened>;
  onChange(handler: () => void): Promise<() => void>;
}
