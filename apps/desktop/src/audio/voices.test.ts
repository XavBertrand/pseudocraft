/** One person heard as several voices, on invented words. */
import { describe, expect, it } from "vitest";
import { accepted, change, cutUp, draftOf, namesake, quietVoice, twins, type Change, type Draft } from "./draft";
import type { Paragraph, Transcript } from "./types";

type Said = [voice: number | null, text: string, between?: number[]];

/** Each paragraph lasts two seconds; `between` doubts its first word. */
function transcript(said: Said[], names: Record<number, string> = {}): Transcript {
  return { id: 1, durationMs: said.length * 2_000, names, paragraphs: said.map(([voice, text, between], at): Paragraph => ({
    startMs: at * 2_000, endMs: at * 2_000 + 1_900, voice, text, uncertain: Boolean(between),
    words: text.split(" ").map((word, i) => ({ startMs: at * 2_000 + i * 100, text: word, ...between && i === 0 && { between } })),
  })) };
}
const run = (draft: Draft, ...actions: Change[]) => actions.reduce(change, draft);
const words = (draft: Draft) => draft.blocks.flatMap((block) => block.text.split(" "));
const doubts = (draft: Draft) => draft.blocks.filter((block) => block.uncertain).length;
const name = (voice: number, name: string): Change => ({ type: "name", voice, name, at: 0 });

// Two people; the second is heard as voices 2 and 3, half over each other.
const split: Said[] = [
  [1, "Vous confirmez la date ?"], [2, "Oui, je"], [3, "crois que", [2, 3]], [2, "c’était en", [2, 3]],
  [3, "mars."], [1, "Très bien."], [2, "Voilà."],
];

describe("two voices for one person", () => {
  it("become one voice with one name, its neighbours joined, no word lost or moved", () => {
    const start = draftOf(transcript(split));
    const one = run(start, { type: "same", voice: 3, as: 2 });
    expect(one.blocks.map((block) => [block.voice, block.text])).toEqual([
      [1, "Vous confirmez la date ?"], [2, "Oui, je crois que c’était en mars."], [1, "Très bien."], [2, "Voilà."],
    ]);
    expect(one.voices).toEqual([1, 2]);
    expect(one.joined).toEqual([2, 3]);
    expect(one.blocks[1].startMs).toBe(start.blocks[1].startMs);
    expect(words(one)).toEqual(words(start));
    expect([doubts(start), doubts(one)]).toEqual([2, 0]);
    expect(accepted(one).paragraphs).toHaveLength(4);
  });

  it("is undone in one step, and the voice can be renamed afterwards", () => {
    const start = draftOf(transcript(split, { 2: "Mme Aubrac" }));
    const one = run(start, { type: "same", voice: 3, as: 2 });
    const back = run(one, { type: "undo" });
    expect(back.blocks).toEqual(start.blocks);
    expect(back.voices).toEqual([1, 2, 3]);
    expect(back.joined).toBeNull();
    expect(run(one, name(2, "M. Brissac")).names).toEqual({ 2: "M. Brissac" });
    expect(run(one, name(2, "M. Brissac")).joined).toBeNull();
  });

  it("keeps a doubt with a third voice, with a voice without a number, or far from any", () => {
    for (const between of [[1, 2, 3], [0, 3], [3]]) {
      const one = run(draftOf(transcript([[1, "Bonjour."], [3, "Alors voilà", between]])), { type: "same", voice: 3, as: 2 });
      // Voice 2 does not speak here: nothing to bring together.
      expect(doubts(one)).toBe(1);
      const two = run(draftOf(transcript([[2, "Bonjour."], [3, "Alors voilà", between]])), { type: "same", voice: 3, as: 2 });
      expect(doubts(two)).toBe(1);
    }
  });

  it("still separates paragraphs more than ten seconds apart", () => {
    const apart = transcript([[2, "Un."], [3, "Deux."]]);
    apart.paragraphs[1].startMs = 30_000;
    const one = run(draftOf(apart), { type: "same", voice: 3, as: 2 });
    expect(one.blocks.map((block) => [block.voice, block.text])).toEqual([[2, "Un."], [2, "Deux."]]);
  });

  it("leaves alone paragraphs which were already of one of the two voices", () => {
    const one = run(draftOf(transcript([[2, "Un."], [2, "Deux."], [1, "Trois."], [3, "Quatre."]])), { type: "same", voice: 3, as: 2 });
    expect(one.blocks.map((block) => block.text)).toEqual(["Un.", "Deux.", "Trois.", "Quatre."]);
  });

  it("never joins the real turns of a conversation, nor the three voices of three people", () => {
    const turns: Said[] = [[1, "Qui ?"], [2, "Moi."], [1, "Quand ?"], [3, "Lundi."], [2, "Oui."]];
    const one = run(draftOf(transcript(turns)), { type: "same", voice: 3, as: 2 });
    expect(one.blocks.map((block) => block.text)).toEqual(["Qui ?", "Moi.", "Quand ?", "Lundi. Oui."]);
    expect(one.blocks.map((block) => block.voice)).toEqual([1, 2, 1, 2]);
  });
});

describe("names of voices", () => {
  it("are one without case, accents or extra spaces, and no nearer", () => {
    const named = (second: string) => run(draftOf(transcript(split)), name(2, "Hélène  Aubrac"), name(3, second));
    expect(namesake(named(" helene aubrac "), 3)).toBe(2);
    expect(twins(named("HÉLÈNE AUBRAC"))).toEqual([2, 3]);
    for (const near of ["Helene Aubrak", "Hélène", "Aubrac Hélène", ""]) expect(namesake(named(near), 3)).toBeNull();
    expect(namesake(draftOf(transcript(split)), 3)).toBeNull();
  });

  it("are found twice on a transcript read back, which can be joined without the recording", () => {
    // Read back: one number already, and each end is the next start.
    const read = transcript([[1, "Bonjour."], [2, "Je viens"], [2, "pour le bail."], [1, "Bien."]], { 2: "Mme Aubrac" });
    read.paragraphs.forEach((paragraph, at) => { paragraph.endMs = read.paragraphs[at + 1]?.startMs ?? 10_800_000; });
    const start = draftOf(read);
    expect(cutUp(start)).toBe(true);
    const one = run(start, { type: "regroup" });
    expect(one.blocks.map((block) => block.text)).toEqual(["Bonjour.", "Je viens pour le bail.", "Bien."]);
    expect(cutUp(one)).toBe(false);
  });
});

describe("a voice which says very little", () => {
  const long = "un deux trois quatre cinq six sept huit neuf dix onze";

  it("is asked about until it has a name or is said to be somebody else", () => {
    const start = draftOf(transcript([[1, long], [2, long], [3, "Oui."]]));
    expect(quietVoice(start, [])).toEqual({ voice: 3, key: 2 });
    expect(quietVoice(start, [3])).toBeNull();
    expect(quietVoice(run(start, name(3, "Me Sorel")), [])).toBeNull();
    expect(quietVoice(draftOf(transcript([[1, long], [2, "un deux"]])), [])).toBeNull();
  });
});

describe("on random transcripts", () => {
  it("keeps the same words in the same order, and moves no voice but the one joined", () => {
    let seed = 7;
    const next = (limit: number) => { seed = (seed * 48271) % 2147483647; return seed % limit; };
    for (let round = 0; round < 500; round++) {
      const said: Said[] = Array.from({ length: 1 + next(30) }, (_, at) => {
        const voice = next(5) || null;
        return [voice, `m${at} n${at}`, next(3) ? undefined : [voice ?? 0, next(5)]];
      });
      const start = draftOf(transcript(said));
      if (start.voices.length < 2) continue;
      const [voice, as] = [start.voices[next(start.voices.length)]!, start.voices[next(start.voices.length)]!];
      const one = change(start, { type: "same", voice, as });
      expect(words(one)).toEqual(words(start));
      const flat = (draft: Draft) => draft.blocks.flatMap((block) => block.text.split(" ").map(() => block.voice));
      const [keep, gone] = [Math.min(voice, as), Math.max(voice, as)];
      expect(flat(one)).toEqual(flat(start).map((was) => was === gone ? keep : was));
      expect(change(one, { type: "undo" }).blocks).toEqual(start.blocks);
    }
  });
});
