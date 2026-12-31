/**
 * The expected names inside the text being corrected: what was written for the
 * user, what is only proposed, and where each stands as the text changes.
 */
export type Mark = {
  start: number;
  end: number;
  /** What was heard, and the name it is or may be. */
  heard: string;
  name: string;
  state: "written" | "proposed";
};

export type Marked = { text: string; marks: Mark[] };

/** `text` with `[start, end)` replaced, the marks after it moved along. */
function replaced({ text, marks }: Marked, start: number, end: number, by: string): Marked {
  const shift = by.length - (end - start);
  return {
    text: text.slice(0, start) + by + text.slice(end),
    marks: marks.flatMap((mark) => mark.end <= start ? [mark]
      : mark.start >= end ? [{ ...mark, start: mark.start + shift, end: mark.end + shift }] : []),
  };
}

/** The paragraph as first read: what leaves no doubt is written. */
export function marked(text: string, spellings: { start: number; end: number; name: string; certain: boolean }[]): Marked {
  // From the end, so that what is still to do does not move.
  return [...spellings].sort((a, b) => b.start - a.start).reduce<Marked>((now, { start, end, name, certain }) => {
    const heard = text.slice(start, end);
    if (!certain) return { ...now, marks: [{ start, end, heard, name, state: "proposed" }, ...now.marks] };
    const next = replaced(now, start, end, name);
    return { ...next, marks: [{ start, end: start + name.length, heard, name, state: "written" }, ...next.marks] };
  }, { text, marks: [] });
}

/** After the user typed: what they touched is theirs, and marked no more. */
export function retyped({ text, marks }: Marked, next: string): Marked {
  let before = 0;
  while (before < text.length && text[before] === next[before]) before++;
  let after = 0;
  while (after < text.length - before && after < next.length - before
    && text[text.length - 1 - after] === next[next.length - 1 - after]) after++;
  const end = text.length - after;
  const shift = next.length - text.length;
  return {
    text: next,
    marks: marks.flatMap((mark) => mark.end <= before ? [mark]
      : mark.start >= end ? [{ ...mark, start: mark.start + shift, end: mark.end + shift }] : []),
  };
}

const same = (mark: Mark, heard: string, name: string) => mark.heard === heard && mark.name === name;

/** One answer for every place of one pair: undo what was written, write what
 * was proposed, or leave it. None is proposed again. */
export function answered(block: Marked, heard: string, name: string, answer: "undo" | "write" | "leave"): Marked {
  const state = answer === "undo" ? "written" : "proposed";
  return block.marks.filter((mark) => mark.state === state && same(mark, heard, name))
    .sort((a, b) => b.start - a.start)
    .reduce<Marked>((now, { start, end }) => {
      const others = { ...now, marks: now.marks.filter((mark) => mark.start !== start) };
      if (answer === "leave") return others;
      const by = answer === "undo" ? heard : name;
      const next = replaced(others, start, end, by);
      if (answer === "undo") return next;
      const written: Mark = { start, end: start + by.length, heard, name, state: "written" };
      return { ...next, marks: [...next.marks, written].sort((a, b) => a.start - b.start) };
    }, block);
}

/** The part of `marks` inside `[from, to)`, as positions of that part. */
export const within = (marks: Mark[], from: number, to: number): Mark[] =>
  marks.filter((mark) => mark.start >= from && mark.end <= to)
    .map((mark) => ({ ...mark, start: mark.start - from, end: mark.end - from }));

const word = (name: string) => new RegExp(`(?<![\\p{L}\\p{N}])${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?![\\p{L}\\p{N}])`, "gu");

export const occurrences = (text: string, name: string) => text.match(word(name))?.length ?? 0;

export function everywhere(block: Marked, from: string, to: string): Marked {
  const found = [...block.text.matchAll(word(from))].map((match) => match.index).reverse();
  return found.reduce((now, at) => replaced(now, at, at + from.length, to), block);
}

/** The one word the user wrote otherwise between two texts: a capitalized one,
 * or with `any` a word of four letters or more. */
export function renamed(before: string, after: string, any = false): [string, string] | null {
  const words = (text: string) => text.match(/[\p{L}\p{N}-]+/gu) ?? [];
  const [was, is] = [words(before), words(after)];
  if (was.length !== is.length) return null;
  const changed = was.flatMap((old, at) => old === is[at] ? [] : [[old, is[at]] as [string, string]]);
  const [first] = changed;
  if (!first || changed.some(([old, now]) => old !== first[0] || now !== first[1])) return null;
  return first.every((name) => /^\p{Lu}/u.test(name)) || (any && first[0].length >= 4) ? first : null;
}
