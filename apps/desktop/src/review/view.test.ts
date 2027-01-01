import { expect, test } from "vitest";
import { candidate, draft, name, question, spans } from "./fixtures";
import { reviewModel } from "./model";
import { blocks, exactMarks, excerpt, marks, uncovered, unknownReplacement, written } from "./view";

const text = "Élise Zorvane écrit à Quillon.\r\nÉlise attend l’avis de Solvaret.";
const bytes = (value: string) => spans(text, value);
const review = draft(text, {
  names: [name(text, "Élise"), name(text, "Zorvane", { status: "ask" })],
  candidates: [candidate(text, "Quillon")],
}, { identifierReviews: [question(text, "Solvaret")] });
const words = () => reviewModel(review, { actions: [], answers: [] }).words;

test("builds a provisional copy from base pseudonyms and leaves open questions as written", () => {
  const list = marks(text, words(), true);
  expect(written(text, list)).toBe("Faux-Élise Zorvane écrit à Quillon.\r\nFaux-Élise attend l’avis de Solvaret.");
  expect(list.map(mark => mark.state)).toEqual(["hidden", "question", "oubli", "hidden", "question"]);
});

test("marks a hidden word without a pseudonym rather than showing it as written", () => {
  const item = question(text, "Solvaret");
  const hidden = reviewModel(review, { actions: [], answers: [{ start: item.start, end: item.end,
    category: item.category, decision: { action: "separate" } }] }).words;
  expect(written(text, marks(text, hidden, true))).toContain(`de ${unknownReplacement}.`);
});

test("changes the exact copy only where the native side says so", () => {
  const replacements = [...bytes("Élise"), ...bytes("Zorvane"), ...bytes("Solvaret")]
    .map((span, at) => ({ ...span, category: "person" as const, replacement: `R${at}` }));
  const list = exactMarks(text, words(), replacements)!;
  expect(written(text, list)).toBe("R0 R2 écrit à Quillon.\r\nR1 attend l’avis de R3.");
  expect(list.map(mark => mark.word?.text)).toEqual(["Élise", "Zorvane", "Quillon", "Élise", "Solvaret"]);
});

test("refuses replacements which do not fit the text", () => {
  const [first] = bytes("Élise");
  const item = { category: "person" as const, replacement: "R" };
  expect(exactMarks(text, [], [{ ...item, start: 1, end: first!.end }])).toBeNull();
  expect(exactMarks(text, [], [{ ...item, ...first! }, { ...item, ...first! }])).toBeNull();
  expect(exactMarks(text, [], [{ ...item, start: 0, end: 4000 }])).toBeNull();
});

test("cuts blocks after lines and never inside a mark", () => {
  const list = marks(text, words());
  const cut = blocks(text, list, 1);
  expect(cut.map(block => text.slice(block.from, block.to)).join("")).toBe(text);
  expect(cut).toHaveLength(2);
  expect(cut.flatMap(block => block.marks)).toEqual(list);
  const across = [{ ...list[0]!, from: 25, to: 40 }];
  expect(blocks(text, across, 1)[0]!.to).toBe(40);
});

test("quotes the sentence of a question", () => {
  const at = text.indexOf("Solvaret");
  expect(excerpt(text, at, at + 8)).toEqual({ before: "Élise attend l’avis de ", value: "Solvaret", after: "." });
});

const said = (values: string[]) => values.flatMap(value => bytes(value))
  .map(span => ({ ...span, category: "person" as const, replacement: "R" }));
const twoNames = () => reviewModel(draft(text, { names: [name(text, "Élise"), name(text, "Zorvane")] }),
  { actions: [], answers: [] }).words;

test("accepts a copy whose replacements cover every hidden occurrence", () => {
  expect(uncovered(text, twoNames(), said(["Élise", "Zorvane"]))).toBeNull();
});

test("refuses a hidden word which is not replaced at all", () => {
  expect(uncovered(text, twoNames(), said(["Élise"]))).toMatchObject({ word: { text: "Zorvane" }, occurrence: 0 });
  expect(exactMarks(text, twoNames(), said(["Élise"]))).toBeNull();
});

test("refuses one occurrence left out of two", () => {
  const list = [said(["Élise"])[0]!, ...said(["Zorvane"])];
  expect(uncovered(text, twoNames(), list)).toMatchObject({ word: { text: "Élise" }, occurrence: 1 });
  expect(exactMarks(text, twoNames(), list)).toBeNull();
});

test("refuses a partial replacement", () => {
  const [first, ...rest] = said(["Élise", "Zorvane"]);
  // "Él" only: É takes two bytes.
  expect(uncovered(text, twoNames(), [{ ...first!, end: first!.start + 3 }, ...rest]))
    .toMatchObject({ word: { text: "Élise" }, occurrence: 0 });
});

test("accepts a compound name replaced in one piece", () => {
  expect(uncovered(text, twoNames(), said(["Élise Zorvane", "Élise attend"]))).toBeNull();
  expect(written(text, exactMarks(text, twoNames(), said(["Élise Zorvane", "Élise attend"]))!))
    .toBe("R écrit à Quillon.\r\nR l’avis de Solvaret.");
});

test("accepts punctuation left between the replacements of an address", () => {
  const address = "Siège : 8, allée des Cormins (99410).";
  const whole = spans(address, "8, allée des Cormins (99410)")[0]!;
  const words = reviewModel(draft(address, { replaced: [{ kind: "street", original: address.slice(8, -1),
    replacement: "X", occurrences: [whole], canKeep: true }] }), { actions: [], answers: [] }).words;
  const pieces = ["8", "allée des Cormins", "99410"].map(value =>
    ({ ...spans(address, value)[0]!, category: "address" as const, replacement: "R" }));
  expect(uncovered(address, words, pieces)).toBeNull();
  expect(uncovered(address, words, pieces.slice(0, 2))).not.toBeNull();
});
