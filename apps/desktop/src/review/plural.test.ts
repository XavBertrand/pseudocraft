/** The plural of a hidden word is asked as one more: « Cacher aussi … ? ». */
import { expect, test } from "vitest";
import type { ReviewDraft } from "../types/workspace";
import { reviewModel } from "./model";

const text = "Il parle d’apiculture, des Apicultures et des ruches.";
const bytes = (part: string) => new TextEncoder().encode(part).length;
const at = (word: string) => {
  const start = bytes(text.slice(0, text.indexOf(word)));
  return { start, end: start + bytes(word) };
};

test("the question about a plural says the singular is hidden already", () => {
  const review = {
    token: "t", filename: "piece", text,
    entities: [{ ...at("apiculture"), index: 0, category: "sensitive_data", source: "rule" }],
    identifierReviews: ["Apicultures", "ruches"].map((word, index) => ({
      ...at(word), index, category: "sensitive_data", reason: "identifier", candidates: [], canKeepInClear: true,
    })),
  } as unknown as ReviewDraft;
  const words = reviewModel(review, { actions: [], answers: [] }).words;
  const asked = words.filter(word => word.state === "question").map(word => [word.text, word.plural]);
  expect(asked).toEqual([["Apicultures", true], ["ruches", false]]);
});
