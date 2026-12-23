/** Invented reviews for the tests of the review model. */
import type { NameCandidate, NameEntry, NameMap, PendingOccurrence, ReviewDraft,
  RejectedName } from "../types/workspace";

const size = (text: string) => new TextEncoder().encode(text).length;

/** The UTF-8 range of every writing of `value`, as whole words. */
export function spans(text: string, value: string) {
  const found: { start: number; end: number }[] = [];
  for (let at = text.indexOf(value); at >= 0; at = text.indexOf(value, at + value.length)) {
    if (/\p{L}|\p{N}/u.test(`${text[at - 1] ?? ""}${text[at + value.length] ?? ""}`)) continue;
    const start = size(text.slice(0, at));
    found.push({ start, end: start + size(value) });
  }
  return found;
}

export const draft = (text: string, names: Partial<NameMap> = {}, rest: Partial<ReviewDraft> = {}): ReviewDraft => ({
  token: "t", filename: "note.txt", text, entities: [],
  names: { names: [], candidates: [], replaced: [], kept: [], revision: "r", ...names }, ...rest,
});

export const name = (text: string, original: string, more: Partial<NameEntry> = {}): NameEntry => ({
  key: original.toLowerCase(), original, pseudonym: `Faux-${original}`, role: "surname", status: "auto",
  occurrences: spans(text, original), parts: spans(text, original), attachedAutomatically: false, ...more,
});

export const rejectedName = (text: string, original: string): RejectedName => ({
  key: original.toLowerCase(), original, occurrences: spans(text, original),
});

export const candidate = (text: string, surface: string, more: Partial<NameCandidate> = {}): NameCandidate => ({
  key: surface.toLowerCase(), surface, reason: "model_person_not_admitted", occurrences: spans(text, surface),
  attach: true, ...more,
});

export const question = (text: string, value: string, more: Partial<PendingOccurrence> = {}, nth = 0): PendingOccurrence => ({
  ...spans(text, value)[nth]!, category: "organization", reason: "ambiguous_identity", candidates: [],
  canKeepInClear: true, canReclassifyIdentity: true, ...more,
});
