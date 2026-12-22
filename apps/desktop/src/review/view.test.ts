import { expect, test } from "vitest";
import { candidate, draft, name, question, spans } from "./fixtures";
import { reviewModel } from "./model";
import { blocks, exactMarks, excerpt, marks, unknownReplacement, written } from "./view";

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
