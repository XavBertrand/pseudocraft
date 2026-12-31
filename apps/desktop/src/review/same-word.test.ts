/**
 * A word written wrong in one place, then put right: what the native side gives
 * the screen holds one word with every writing, and one replacement.
 * `same-word.cases.json` is written and kept up to date by a native test.
 */
import { expect, test } from "vitest";
import type { ReviewDraft } from "../types/workspace";
import cases from "./same-word.cases.json";
import { reviewModel } from "./model";
import { exactMarks, type Replacements, written as copy } from "./view";

type Case = {
  how: string; flow: string; text: string;
  after: Pick<ReviewDraft, "entities" | "identifierReviews" | "names">; replacements: Replacements;
};

test.each(cases as unknown as Case[])("$how, $flow: one word and one replacement, nothing of the old spelling",
  ({ how, text, after, replacements }) => {
    const review: ReviewDraft = { token: "t", filename: "piece", text, ...after };
    const model = reviewModel(review, { actions: [], answers: [] });
    expect(JSON.stringify([text, review.names, model.words.map(word => word.text)])).not.toContain("apicolture");
    const words = model.words.filter(word => word.text.toLowerCase() === "apiculture");
    expect(words).toHaveLength(1);
    const hidden = words.filter(word => word.state === "hidden");
    expect(hidden).toHaveLength(1);
    expect(hidden[0]!.occurrences.length).toBeGreaterThanOrEqual(5);
    const marks = exactMarks(text, model.words, replacements, review.names?.voices);
    expect(marks).not.toBeNull();
    const taken = new Set(marks!.filter(mark => mark.word === hidden[0]).map(mark => mark.replacement));
    // "Autre" gives each capitalization its own, so that each comes back as it was.
    expect(taken.size).toBe(how === "other" ? 2 : 1);
    expect(copy(text, marks!)).not.toMatch(/apiculture /i);
  });
