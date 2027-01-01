/**
 * What the names review shows of a document. Pure: ranges come from the model
 * and, for the exact copy, from the native preparation only.
 */
import type { NameMap, PreparedReview } from "../types/workspace";
import { categoryOf, type Word, type WordCategory, type WordState } from "./model";
import { positions } from "./positions";

export interface Mark {
  /** String indices in the original text. */
  from: number;
  to: number;
  /** Absent for a replacement no word of the review covers. */
  word?: Word;
  /** Index in `word.occurrences`. */
  occurrence: number;
  state: WordState;
  category: WordCategory | null;
  /** What replaces the original in the copy. `null`: the original stays. */
  replacement: string | null;
}

export type Replacements = PreparedReview["replacements"];
export type Voices = NonNullable<NameMap["voices"]>;

/** Written in a provisional copy when the native side gives no pseudonym yet. */
export const unknownReplacement = "[…]";
const rank: Record<WordState, number> = { question: 0, oubli: 1, visible: 2, hidden: 3 };

/** The marks of the original text, or of the provisional copy. Never overlapping. */
export function marks(text: string, words: Word[], copy = false): Mark[] {
  const all = words.flatMap(word => word.occurrences.map((at, occurrence): Mark => ({
    from: at.from, to: at.to, word, occurrence, state: at.state, category: word.category,
    replacement: copy && at.state === "hidden" ? word.replacement ?? unknownReplacement : null,
  })));
  return separate(text.length, all);
}

/** Keeps the most urgent of overlapping marks, in the order of the text. */
function separate(length: number, all: Mark[], taken = new Uint8Array(length)) {
  const kept = all.sort((a, b) => rank[a.state] - rank[b.state] || a.from - b.from || b.to - a.to)
    .filter(mark => {
      for (let at = mark.from; at < mark.to; at++) if (taken[at]) return false;
      taken.fill(1, mark.from, mark.to);
      return true;
    });
  return kept.sort((a, b) => a.from - b.from);
}

/**
 * The first hidden occurrence whose letters or digits the native replacements
 * do not all cover: the copy would show in clear what the screen calls hidden.
 * Spaces and punctuation may be left between them, and, in a name typed for a
 * voice, exactly the positions the native side says it keeps.
 */
export function uncovered(text: string, words: Word[], replacements: Replacements, voices: Voices = []) {
  const offsets = positions(text);
  const covered = new Uint8Array(text.length);
  for (const { start, end } of replacements) covered.fill(1, offsets.units[start], offsets.units[end]);
  for (const word of words) {
    for (const [occurrence, at] of word.occurrences.entries()) {
      if (at.state !== "hidden") continue;
      const stays = voices.find(voice => voice.start === at.start && voice.end === at.end)?.stays ?? [];
      const kept = (unit: number) => stays.some(({ start, end }) =>
        offsets.units[start]! <= unit && unit < offsets.units[end]!);
      let unit = at.from;
      for (const character of text.slice(at.from, at.to)) {
        if (!covered[unit] && /[\p{L}\p{M}\p{N}]/u.test(character) && !kept(unit)) return { word, occurrence };
        unit += character.length;
      }
    }
  }
  return null;
}

/**
 * The marks of the exact copy: only the native replacements change the text.
 * `null` when they do not fit it or leave a hidden word readable, so nothing is
 * shown as exact.
 */
export function exactMarks(text: string, words: Word[], replacements: Replacements,
  voices: Voices = []): Mark[] | null {
  const offsets = positions(text);
  const unit = (byte: number) => {
    const at = offsets.units[byte];
    return at !== undefined && offsets.bytes[at] === byte + 1 ? at : null;
  };
  const owners = new Map<number, { word: Word; occurrence: number }>();
  for (const word of words) {
    word.occurrences.forEach((at, occurrence) => {
      for (let unitAt = at.from; unitAt < at.to; unitAt++) {
        const owner = owners.get(unitAt);
        if (!owner || word.state === "hidden") owners.set(unitAt, { word, occurrence });
      }
    });
  }
  const replaced: Mark[] = [];
  const taken = new Uint8Array(text.length);
  let end = 0;
  for (const item of [...replacements].sort((a, b) => a.start - b.start)) {
    const from = unit(item.start);
    const to = unit(item.end);
    if (from === null || to === null || from < end || to <= from) return null;
    end = to;
    taken.fill(1, from, to);
    let owner: { word: Word; occurrence: number } | undefined;
    for (let at = from; at < to && !owner; at++) owner = owners.get(at);
    replaced.push({ from, to, word: owner?.word, occurrence: owner?.occurrence ?? 0, state: "hidden",
      category: owner?.word.category ?? categoryOf(item.category), replacement: item.replacement });
  }
  if (uncovered(text, words, replacements, voices)) return null;
  // What stays in clear keeps its mark, and can still be hidden.
  const clear = marks(text, words).filter(mark => mark.state !== "hidden");
  return [...replaced, ...separate(text.length, clear, taken)].sort((a, b) => a.from - b.from);
}

/** The text of the copy these marks describe. */
export function written(text: string, list: Mark[]) {
  let end = 0;
  let result = "";
  for (const mark of list) {
    if (mark.replacement === null) continue;
    result += text.slice(end, mark.from) + mark.replacement;
    end = mark.to;
  }
  return result + text.slice(end);
}

export interface Block { from: number; to: number; marks: Mark[] }

/** Cuts a long text after line ends, never inside a mark, so it can be drawn in pieces. */
export function blocks(text: string, list: Mark[], size = 1500): Block[] {
  const result: Block[] = [];
  let from = 0;
  let next = 0;
  while (from < text.length) {
    let to = text.indexOf("\n", from + size) + 1 || text.length;
    let last = next;
    while (last < list.length && list[last]!.from < to) last++;
    if (last > next) to = Math.max(to, list[last - 1]!.to);
    result.push({ from, to, marks: list.slice(next, last) });
    next = last;
    from = to;
  }
  return result;
}

/** The sentence around a range, shortened, for a question card. */
export function excerpt(text: string, from: number, to: number, width = 52) {
  const line = text.lastIndexOf("\n", from - 1) + 1;
  let before = text.slice(Math.max(line, from - 200), from).split(/(?<=[.!?]) /u).pop()!;
  const end = text.indexOf("\n", to);
  let after = text.slice(to, Math.min(end < 0 ? text.length : end, to + 200)).split(/(?<=[.!?])\s/u)[0]!.trimEnd();
  if (before.length > width) before = `… ${before.slice(-width).replace(/^\S*\s/u, "")}`;
  if (after.length > width) after = `${after.slice(0, width).replace(/\s\S*$/u, "")} …`;
  return { before, value: text.slice(from, to), after };
}
