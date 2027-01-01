import type { AudioStatus } from "./types";

export function clock(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  return [seconds / 3600, (seconds / 60) % 60, seconds % 60]
    .map((part) => String(Math.floor(part)).padStart(2, "0")).join(":");
}

/** Writing the words takes this many times longer than telling voices apart. */
const WORDS_AFTER_VOICES = 2.6;

/**
 * Minutes left, from the pace of the current stage; `null` while too little is
 * done to tell.
 */
export function minutesLeft(running: NonNullable<AudioStatus["running"]>): number | null {
  const { stage, doneMs, totalMs, stageElapsedMs } = running;
  if ((stage !== "voices" && stage !== "words") || stageElapsedMs < 3000 || doneMs < totalMs / 50) return null;
  const pace = stageElapsedMs / doneMs;
  const after = stage === "voices" ? pace * totalMs * WORDS_AFTER_VOICES : 0;
  return Math.round((pace * (totalMs - doneMs) + after) / 60_000);
}
