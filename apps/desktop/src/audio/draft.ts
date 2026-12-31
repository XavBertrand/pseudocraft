/**
 * The transcript as the user is correcting it: pure, so that every change can be
 * tested and undone. Blocks are never mutated, which lets the screen redraw
 * only the one which changed.
 */
import { answered, everywhere, marked, retyped, within, type Mark } from "./spelling";
import type { Paragraph, Transcript } from "./types";

export type Block = {
  key: number;
  voice: number | null;
  startMs: number;
  endMs: number;
  text: string;
  /** Speech nobody wrote down: left empty, its mark stays in the copy. */
  gap: boolean;
  uncertain: boolean;
  words: Paragraph["words"];
  /** Expected names written or proposed in `text`. */
  marks: Mark[];
};

type State = { blocks: Block[]; names: Record<number, string>; voices: number[] };

export type Draft = State & {
  nextKey: number;
  past: State[];
  /** The two voices the last change brought together. */
  joined?: [number, number] | null;
  /** What the last change typed in, and when: a burst of typing is undone at once. */
  typing: { in: string; at: number } | null;
};

export type Change =
  | { type: "text"; key: number; text: string; at: number }
  | { type: "name"; voice: number; name: string; at: number }
  | { type: "voice"; key: number; voice: number | null | "new" }
  | { type: "split"; key: number; at: number }
  | { type: "merge"; key: number }
  | { type: "same"; voice: number; as: number }
  | { type: "regroup" }
  | { type: "spelling"; heard: string; name: string; answer: "undo" | "write" | "leave" }
  | { type: "everywhere"; from: string; to: string }
  | { type: "undo" };

const BURST_MS = 1500;
const HISTORY = 200;

export function draftOf(transcript: Transcript): Draft {
  const blocks = transcript.paragraphs.map((paragraph, key): Block => ({
    key,
    voice: paragraph.voice,
    startMs: paragraph.startMs,
    endMs: paragraph.endMs,
    ...marked(paragraph.text ?? "", paragraph.spellings ?? []),
    gap: paragraph.text === null,
    uncertain: paragraph.uncertain,
    words: paragraph.words,
  }));
  const voices = [...new Set(blocks.flatMap(({ voice }) => voice === null ? [] : [voice]))].sort((a, b) => a - b);
  return { blocks, names: { ...transcript.names }, voices, nextKey: blocks.length, past: [], typing: null };
}

/** A gap still empty would lose its mark if joined to anything. */
export const canMerge = (previous: Block | undefined, block: Block) =>
  Boolean(previous && previous.text.trim() && block.text.trim());

const tokens = (text: string) =>
  text.toLocaleLowerCase("fr").split(/\s+/).map((word) => word.replace(/[^\p{L}\p{N}]/gu, "")).filter(Boolean);

/**
 * Which word of the block starts what follows the cut, when it can be told: the
 * words on both sides are the ones which were heard, at a single place.
 */
export function wordAtCut(block: Block, left: string, right: string): number | null {
  const heard = block.words.map(({ text }) => tokens(text).join(""));
  const before = tokens(left).slice(-3);
  const after = tokens(right).slice(0, 3);
  if (!after.length) return null;
  const follows = heard.flatMap((_, at) => after.every((word, i) => heard[at + i] === word) ? [at] : []);
  const exact = follows.filter((at) => before.every((word, i) => heard[at - before.length + i] === word));
  const found = exact.length ? exact : follows;
  return found.length === 1 ? found[0] : null;
}

function split(draft: Draft, key: number, at: number): Draft {
  const index = draft.blocks.findIndex((block) => block.key === key);
  const block = draft.blocks[index];
  if (!block) return draft;
  const left = block.text.slice(0, at).trim();
  const right = block.text.slice(at).trim();
  if (!left || !right) return draft;
  const word = wordAtCut(block, left, right);
  // The time of the word when it is known, the paragraph's otherwise.
  const cut = word === null ? null : block.words[word].startMs;
  const from = block.text.indexOf(left);
  const then = block.text.indexOf(right, at);
  const first: Block = { ...block, text: left, marks: within(block.marks, from, from + left.length), endMs: cut ?? block.endMs,
    words: word === null ? block.words : block.words.slice(0, word) };
  const second: Block = { ...block, key: draft.nextKey, text: right, marks: within(block.marks, then, then + right.length), startMs: cut ?? block.startMs, gap: false,
    words: word === null ? [] : block.words.slice(word) };
  const blocks = draft.blocks.slice();
  blocks.splice(index, 1, first, second);
  return { ...draft, blocks, nextKey: draft.nextKey + 1 };
}

function merge(draft: Draft, key: number): Draft {
  const index = draft.blocks.findIndex((block) => block.key === key);
  const previous = draft.blocks[index - 1];
  const block = draft.blocks[index];
  if (!block || !canMerge(previous, block)) return draft;
  const blocks = draft.blocks.slice();
  blocks.splice(index - 1, 2, {
    ...previous,
    text: `${previous.text.trim()} ${block.text.trim()}`,
    marks: [
      ...within(previous.marks, previous.text.indexOf(previous.text.trim()), previous.text.length),
      ...within(block.marks, block.text.indexOf(block.text.trim()), block.text.length)
        .map((mark) => ({ ...mark, start: mark.start + previous.text.trim().length + 1, end: mark.end + previous.text.trim().length + 1 })),
    ],
    startMs: Math.min(previous.startMs, block.startMs),
    endMs: Math.max(previous.endMs, block.endMs),
    gap: false,
    uncertain: previous.uncertain || block.uncertain,
    words: [...previous.words, ...block.words],
  });
  return { ...draft, blocks };
}

/** A silence this long still separates two paragraphs of one voice. */
const PAUSE_MS = 10_000;
/** A word is rarely longer: the end of a paragraph read back is not known. */
const WORD_MS = 600;

/** Names are compared without case, accents or extra spaces; no nearer. */
const folded = (name: string) =>
  name.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase("fr").replace(/\s+/g, " ").trim();

/** Another voice already bearing the name of this one. */
export function namesake(draft: Draft, voice: number): number | null {
  const name = folded(draft.names[voice] ?? "");
  return name ? draft.voices.find((other) => other !== voice && folded(draft.names[other] ?? "") === name) ?? null : null;
}

/** Two voices which bear one name and were not brought together. */
export function twins(draft: Draft): [number, number] | null {
  for (const voice of draft.voices) {
    const other = namesake(draft, voice);
    if (other !== null) return voice < other ? [voice, other] : [other, voice];
  }
  return null;
}

function pause(previous: Block, block: Block) {
  const end = Math.min(previous.endMs, previous.startMs + tokens(previous.text).length * WORD_MS);
  return block.startMs - end;
}

/** Joins the paragraphs which `together` names, each with the one before. */
function joinUp(draft: Draft, together: (previous: Block, block: Block) => boolean): Draft {
  // As they were: a paragraph grown by a join is told by its last part.
  const parts = draft.blocks;
  return parts.reduce((joined, block, at) => {
    const before = parts[at - 1];
    if (!before || !together(before, block) || pause(before, block) >= PAUSE_MS) return joined;
    return merge(joined, block.key);
  }, draft);
}

/** Whether one voice is cut into paragraphs which follow each other. */
const sameSpeaker = (previous: Block, block: Block) => block.voice !== null && previous.voice === block.voice;
export const cutUp = (draft: Draft) => joinUp(draft, sameSpeaker) !== draft;

/**
 * Two voices are one person: one number, neighbours joined, and no more doubt
 * between the two. A doubt with a third voice, or with none, stays.
 */
function same(draft: Draft, voice: number, as: number): Draft {
  if (voice === as || !draft.voices.includes(voice) || !draft.voices.includes(as)) return draft;
  const keep = Math.min(voice, as);
  const gone = Math.max(voice, as);
  const was = new Map(draft.blocks.map((block) => [block.key, block.voice]));
  const blocks = draft.blocks.map((block): Block => {
    let settled = false;
    let doubted = false;
    const words = block.words.map((word) => {
      if (!word.between) return word;
      const between = [...new Set(word.between.map((other) => other === gone ? keep : other))];
      if (between.length === 1 && word.between.length > 1) {
        settled = true;
        const { between: _, ...sure } = word;
        return sure;
      }
      doubted = true;
      return { ...word, between };
    });
    return { ...block, words, voice: block.voice === gone ? keep : block.voice,
      uncertain: block.uncertain && (doubted || !settled) };
  });
  const names = { ...draft.names };
  const name = names[as]?.trim() ? names[as] : names[voice];
  delete names[gone];
  if (name) names[keep] = name;
  const one: Draft = { ...draft, blocks, names, voices: draft.voices.filter((other) => other !== gone) };
  const either = [voice, as];
  return { ...joinUp(one, (previous, block) => {
    const first = was.get(previous.key)!;
    const then = was.get(block.key)!;
    return first !== then && either.includes(first!) && either.includes(then!);
  }), joined: [keep, gone] };
}

/** A voice says so little beside the one which speaks most. */
const QUIET = 10;

/**
 * A voice which may not be somebody: it has no name yet and under a tenth of
 * the words of the voice which speaks most. With its longest paragraph.
 */
export function quietVoice(draft: Draft, apart: number[]): { voice: number; key: number } | null {
  const said = new Map<number, { words: number; key: number; longest: number }>();
  for (const block of draft.blocks) {
    if (block.voice === null) continue;
    const count = tokens(block.text).length;
    const so = said.get(block.voice) ?? { words: 0, key: block.key, longest: 0 };
    said.set(block.voice, { words: so.words + count,
      ...count > so.longest ? { key: block.key, longest: count } : { key: so.key, longest: so.longest } });
  }
  const most = Math.max(0, ...[...said.values()].map(({ words }) => words));
  const found = [...said].find(([voice, { words }]) => words > 0 && words * QUIET < most
    && !apart.includes(voice) && !draft.names[voice]?.trim());
  return found ? { voice: found[0], key: found[1].key } : null;
}

const update = (blocks: Block[], key: number, patch: Partial<Block>) =>
  blocks.map((block) => block.key === key ? { ...block, ...patch } : block);

function apply(draft: Draft, change: Exclude<Change, { type: "undo" }>): Draft {
  switch (change.type) {
    case "text": return { ...draft, blocks: draft.blocks.map((block) =>
      block.key === change.key ? { ...block, ...retyped(block, change.text) } : block) };
    case "spelling": return { ...draft, blocks: draft.blocks.map((block) =>
      ({ ...block, ...answered(block, change.heard, change.name, change.answer) })) };
    case "everywhere": return { ...draft, blocks: draft.blocks.map((block) =>
      ({ ...block, ...everywhere(block, change.from, change.to) })) };
    case "name": return { ...draft, names: { ...draft.names, [change.voice]: change.name } };
    case "voice": {
      const voice = change.voice === "new" ? Math.max(0, ...draft.voices) + 1 : change.voice;
      const voices = voice !== null && !draft.voices.includes(voice) ? [...draft.voices, voice] : draft.voices;
      // Chosen by the user: no longer in doubt.
      const words = draft.blocks.find((block) => block.key === change.key)?.words.map(({ between: _, ...word }) => word);
      return { ...draft, voices, blocks: update(draft.blocks, change.key, { voice, uncertain: false, ...words && { words } }) };
    }
    case "split": return split(draft, change.key, change.at);
    case "merge": return merge(draft, change.key);
    case "same": return same(draft, change.voice, change.as);
    case "regroup": return joinUp(draft, sameSpeaker);
  }
}

export function change(draft: Draft, action: Change): Draft {
  if (action.type === "undo") {
    const previous = draft.past[draft.past.length - 1];
    return previous ? { ...draft, ...previous, past: draft.past.slice(0, -1), typing: null, joined: null } : draft;
  }
  const next = apply(draft, action);
  if (next === draft) return draft;
  const typing = action.type === "text" ? { in: `text ${action.key}`, at: action.at }
    : action.type === "name" ? { in: `name ${action.voice}`, at: action.at } : null;
  const goesOn = typing && draft.typing && typing.in === draft.typing.in && typing.at - draft.typing.at < BURST_MS;
  const past = goesOn ? draft.past
    : [...draft.past.slice(1 - HISTORY), { blocks: draft.blocks, names: draft.names, voices: draft.voices }];
  return { ...next, joined: action.type === "same" ? next.joined : null, past, typing };
}

/** What the draft says, as accepted: a gap left empty keeps its mark. */
export const accepted = (draft: Draft) => ({
  paragraphs: draft.blocks.map(({ startMs, voice, text, gap }) =>
    ({ startMs, voice, text: gap && !text.trim() ? null : text })),
  names: Object.fromEntries(Object.entries(draft.names).filter(([, name]) => name.trim())),
});
