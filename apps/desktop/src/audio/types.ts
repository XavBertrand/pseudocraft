export type AudioStage = "decoding" | "voices" | "words";

export type AudioStatus = {
  caseId: string | null;
  here: { kind: "chosen" } | { kind: "ready"; id: number } | { kind: "refused"; code: string; message: string } | null;
  running: {
    here: boolean; caseName: string; stage: AudioStage | null;
    doneMs: number; totalMs: number; elapsedMs: number; stageElapsedMs: number;
  } | null;
  readyElsewhere: string[];
};

export type Paragraph = {
  startMs: number; endMs: number;
  /** `null`: nobody in particular. */
  voice: number | null;
  /** `null`: speech nobody wrote down. */
  text: string | null;
  uncertain: boolean;
};

export type Transcript = { id: number; durationMs: number; paragraphs: Paragraph[] };

/** What the user changed in a transcript, kept while the application runs. */
export type Edits = { texts: Record<number, string>; voices: Record<number, string> };

export interface AudioBackend {
  status(): Promise<AudioStatus>;
  knownNames(caseId: string): Promise<string[]>;
  start(caseId: string, names: string[]): Promise<void>;
  transcript(caseId: string): Promise<Transcript>;
  /** 16-bit samples, mono, at 16 kHz. */
  play(caseId: string, startMs: number, endMs: number): Promise<ArrayBuffer>;
  cancel(): Promise<void>;
  discard(caseId: string): Promise<void>;
  onChange(handler: () => void): Promise<() => void>;
}
