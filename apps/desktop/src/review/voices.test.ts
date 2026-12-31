/**
 * What the native side gives the screen for names typed for voices, checked by
 * the screen's own rules. `voices.cases.json` is written and kept up to date by
 * a native test.
 */
import { expect, test } from "vitest";
import type { ReviewDraft } from "../types/workspace";
import written from "./voices.cases.json";
import { reviewModel, type Snapshot } from "./model";
import { exactMarks, type Replacements } from "./view";

type Shown = Pick<ReviewDraft, "entities" | "identifierReviews" | "names">;
type Case = {
  name: string; mode: string; known: boolean; flow: string; text: string; at: number[];
  before: Shown; after: Shown; replacements: Replacements;
};
const cases = written as unknown as Case[];

const review = (entry: Case, shown: Shown): ReviewDraft =>
  ({ token: "t", filename: "piece", text: entry.text, ...shown });

/** The user's one gesture on the review as it opens: "Cacher", or "Personne". */
function gesture(entry: Case): Snapshot {
  const model = reviewModel(review(entry, entry.before), { actions: [], answers: [] });
  if (entry.mode === "hide") return model.hideAll() ?? { actions: [], answers: [] };
  const [start, end] = entry.at as [number, number];
  const size = (to: number) => new TextEncoder().encode(entry.text.slice(0, to)).length;
  return model.hidePassage({ start: size(start), end: size(end) }, "person");
}

/** The exact copy the screen would show, after that gesture. */
function shown(entry: Case, voices = entry.after.names!.voices, replacements = entry.replacements) {
  const after = review(entry, entry.after);
  let snapshot = gesture(entry);
  snapshot = reviewModel(after, snapshot).hideAll() ?? snapshot;
  return exactMarks(after.text, reviewModel(after, snapshot).words, replacements, voices);
}

const label = (entry: Case) => `${entry.name} ${entry.mode} ${entry.known} ${entry.flow}`;

test("every voice name, hidden or said to be a person, gives a copy the screen accepts", () => {
  expect(cases.length).toBeGreaterThan(200);
  expect(cases.filter(entry => shown(entry) === null).map(label)).toEqual([]);
});

test("the same screen blocks a position nothing declares, and a letter nothing replaces", () => {
  const titled = cases.filter(entry => entry.after.names!.voices?.some(voice => voice.stays.length));
  expect(titled.length).toBeGreaterThan(50);
  for (const entry of titled) {
    const voices = entry.after.names!.voices!;
    // One position fewer: the title, or the number, is readable and undeclared.
    expect(shown(entry, voices.map(voice => ({ ...voice, stays: voice.stays.slice(1) }))), label(entry)).toBeNull();
    expect(shown(entry, []), label(entry)).toBeNull();
    // One part of the name which nothing replaces.
    const inside = entry.replacements.find(item => voices[0]!.start <= item.start && item.end <= voices[0]!.end);
    expect(inside, label(entry)).toBeDefined();
    expect(shown(entry, voices, entry.replacements.filter(item => item !== inside)), label(entry)).toBeNull();
  }
});
