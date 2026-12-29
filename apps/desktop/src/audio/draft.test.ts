import { describe, expect, it } from "vitest";
import { canMerge, change, draftOf, wordAtCut, type Change, type Draft } from "./draft";
import { demoTranscript } from "../../dev/audioDemo";

const start = () => draftOf(demoTranscript);
const run = (...actions: Change[]) => actions.reduce(change, start());
const texts = (draft: Draft) => draft.blocks.map((block) => block.text);
const GAP = 2;

describe("correcting a transcript", () => {
  it("lets speech nobody wrote down be written, and keeps its mark when empty", () => {
    expect(start().blocks[GAP]).toMatchObject({ gap: true, text: "" });
    const written = run({ type: "text", key: GAP, text: "Je ne sais pas.", at: 0 });
    expect(written.blocks[GAP]).toMatchObject({ gap: true, text: "Je ne sais pas." });
    expect(change(written, { type: "undo" }).blocks[GAP].text).toBe("");
  });

  it("gives a paragraph another voice, none, or a new one", () => {
    expect(start().blocks[3].uncertain).toBe(true);
    const other = run({ type: "voice", key: 3, voice: 2 });
    expect(other.blocks[3]).toMatchObject({ voice: 2, uncertain: false });
    expect(run({ type: "voice", key: 0, voice: null }).blocks[0].voice).toBeNull();
    const added = run({ type: "voice", key: 4, voice: "new" });
    expect(added.voices).toEqual([1, 2, 3]);
    expect(added.blocks[4].voice).toBe(3);
    const undone = change(added, { type: "undo" });
    expect(undone.voices).toEqual([1, 2]);
    expect(undone.blocks[4].voice).toBeNull();
  });

  it("cuts at the cursor, at the time of the word when it is known", () => {
    const block = start().blocks[0];
    const at = block.text.indexOf("Nous");
    const cut = run({ type: "split", key: 0, at });
    const [first, second] = cut.blocks;
    expect(first.text).toBe("Bonjour Madame Aubrac, je suis Maître Delorme.");
    expect(second.text).toBe("Nous allons reprendre le bail de l’atelier.");
    const word = block.words.find(({ text }) => text === "Nous")!;
    expect(second.startMs).toBe(word.startMs);
    expect(first.endMs).toBe(word.startMs);
    expect(second.voice).toBe(first.voice);
    expect(second.words[0]).toEqual(word);
    expect(cut.blocks).toHaveLength(6);
    expect(change(cut, { type: "undo" }).blocks).toHaveLength(5);
  });

  it("falls back to the paragraph's time when the words were rewritten", () => {
    const rewritten = run({ type: "text", key: 0, text: "Tout autre chose ici.", at: 0 });
    const cut = change(rewritten, { type: "split", key: 0, at: 5 });
    expect(cut.blocks[1].startMs).toBe(rewritten.blocks[0].startMs);
    expect(cut.blocks[0].endMs).toBe(rewritten.blocks[0].endMs);
  });

  it("tells which of two identical words the cut falls on", () => {
    const words = "oui je dis oui merci".split(" ").map((text, i) => ({ text, startMs: i * 100 }));
    const block = { ...start().blocks[0], text: "oui je dis oui merci", words };
    expect(wordAtCut(block, "oui je dis", "oui merci")).toBe(3);
    expect(wordAtCut(block, "", "oui je")).toBe(0);
    expect(wordAtCut(block, "autre", "oui")).toBeNull();
  });

  it("cuts nothing at either end", () => {
    const draft = start();
    for (const at of [0, draft.blocks[0].text.length]) {
      expect(change(draft, { type: "split", key: 0, at })).toBe(draft);
    }
  });

  it("joins a paragraph to the one before, never losing an empty gap", () => {
    const draft = start();
    expect(canMerge(undefined, draft.blocks[0])).toBe(false);
    expect(change(draft, { type: "merge", key: GAP })).toBe(draft);
    expect(change(draft, { type: "merge", key: 3 })).toBe(draft);
    const merged = run({ type: "merge", key: 1 });
    expect(merged.blocks).toHaveLength(4);
    expect(merged.blocks[0]).toMatchObject({ voice: 1, endMs: 21_000 });
    expect(merged.blocks[0].text).toContain("de l’atelier. Bonjour Maître.");
    expect(texts(change(merged, { type: "undo" }))).toEqual(texts(draft));
  });

  it("undoes a burst of typing at once and every other change one by one", () => {
    const typed = run(
      { type: "text", key: 0, text: "A", at: 0 },
      { type: "text", key: 0, text: "Ab", at: 400 },
      { type: "text", key: 0, text: "Abc", at: 800 },
      { type: "name", voice: 1, name: "Me Delorme", at: 900 },
      { type: "text", key: 0, text: "Abcd", at: 1000 },
      { type: "text", key: 0, text: "Abcde", at: 5000 },
    );
    expect(typed.past).toHaveLength(4);
    let draft = change(typed, { type: "undo" });
    expect(draft.blocks[0].text).toBe("Abcd");
    draft = change(change(draft, { type: "undo" }), { type: "undo" });
    expect(draft.names).toEqual({});
    expect(draft.blocks[0].text).toBe("Abc");
    draft = change(draft, { type: "undo" });
    expect(draft.blocks[0].text).toBe(start().blocks[0].text);
    expect(change(draft, { type: "undo" })).toBe(draft);
  });

  it("leaves untouched paragraphs as they are, so that they are not redrawn", () => {
    const draft = start();
    const next = change(draft, { type: "text", key: 0, text: "x", at: 0 });
    expect(next.blocks.slice(1).every((block, i) => block === draft.blocks[i + 1])).toBe(true);
  });
});
