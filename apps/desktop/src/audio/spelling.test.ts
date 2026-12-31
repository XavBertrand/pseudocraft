import { describe, expect, it } from "vitest";
import { change, draftOf, type Draft } from "./draft";
import { occurrences, renamed } from "./spelling";

const paragraph = (text: string, spellings: { start: number; end: number; name: string; certain: boolean }[] = []) =>
  ({ startMs: 0, endMs: 1000, voice: 1, text, uncertain: false, words: [], spellings });
const at = (text: string, word: string, name: string, certain: boolean) =>
  ({ start: text.indexOf(word), end: text.indexOf(word) + word.length, name, certain });

const first = "Vauselin et Marcadet, puis Vauselin.";
const transcript = { id: 1, durationMs: 2000, paragraphs: [
  paragraph(first, [at(first, "Vauselin", "Vauzelin", true), at(first, "Marcadet", "Marcadec", false),
    { start: first.lastIndexOf("Vauselin"), end: first.lastIndexOf("Vauselin") + 8, name: "Vauzelin", certain: true }]),
  paragraph("Vauzelin est parti."),
] };
const texts = (draft: Draft) => draft.blocks.map((block) => block.text);
const spelled = (draft: Draft, answer: "undo" | "write" | "leave", heard: string, name: string) =>
  change(draft, { type: "spelling", heard, name, answer });

describe("expected names in the transcript", () => {
  it("writes what leaves no doubt and only proposes the rest", () => {
    const draft = draftOf(transcript);
    expect(texts(draft)).toEqual(["Vauzelin et Marcadet, puis Vauzelin.", "Vauzelin est parti."]);
    expect(draft.blocks[0].marks.map(({ state }) => state)).toEqual(["written", "proposed", "written"]);
  });

  it("puts back what was heard, only where it was changed, and proposes it no more", () => {
    const draft = spelled(draftOf(transcript), "undo", "Vauselin", "Vauzelin");
    expect(texts(draft)).toEqual([first, "Vauzelin est parti."]);
    expect(draft.blocks[0].marks.map(({ state }) => state)).toEqual(["proposed"]);
  });

  it("writes or leaves a proposal", () => {
    const written = spelled(draftOf(transcript), "write", "Marcadet", "Marcadec");
    expect(texts(written)[0]).toBe("Vauzelin et Marcadec, puis Vauzelin.");
    expect(written.blocks[0].marks).toHaveLength(3);
    const left = spelled(draftOf(transcript), "leave", "Marcadet", "Marcadec");
    expect(texts(left)[0]).toBe("Vauzelin et Marcadet, puis Vauzelin.");
    expect(left.blocks[0].marks).toHaveLength(2);
  });

  it("never writes over what the user typed", () => {
    const typed = change(draftOf(transcript), { type: "text", key: 0, at: 0,
      text: "Oui, Vauzelain et Marcadet, puis Vauzelin." });
    const undone = spelled(typed, "undo", "Vauselin", "Vauzelin");
    expect(texts(undone)[0]).toBe("Oui, Vauzelain et Marcadet, puis Vauselin.");
  });

  it("follows a paragraph cut in two and joined again", () => {
    const cut = change(draftOf(transcript), { type: "split", key: 0, at: "Vauzelin et Marcadet, ".length });
    expect(cut.blocks[1].marks).toEqual([{ start: 5, end: 13, heard: "Vauselin", name: "Vauzelin", state: "written" }]);
    const joined = change(cut, { type: "merge", key: cut.blocks[1].key });
    expect(texts(spelled(joined, "undo", "Vauselin", "Vauzelin"))[0]).toBe(first);
  });

  it("sees one name corrected by hand, and writes it everywhere when asked", () => {
    expect(renamed("Chez Kerven, oui.", "Chez Kervan, oui.")).toEqual(["Kerven", "Kervan"]);
    expect(renamed("il vient", "il revient")).toBeNull();
    expect(renamed("Chez Kerven.", "Chez maître Kervan.")).toBeNull();
    expect(occurrences("Kerven, Kervenic et d’Kerven", "Kerven")).toBe(2);
    const draft = change(draftOf(transcript), { type: "everywhere", from: "Vauzelin", to: "Vosselin" });
    expect(texts(draft)).toEqual(["Vosselin et Marcadet, puis Vosselin.", "Vosselin est parti."]);
  });
});
