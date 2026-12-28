/**
 * For every word of a few invented documents, after every answer, the screen
 * says of each place what the prepared copy does there.
 *
 * The replies are the real engine's, written by the service test
 * `the_screen_replies_are_the_engines`. To renew them, run in turn until both
 * pass: `vitest run src/review/copy.test.ts -u`, then that test with
 * `UPDATE_SCREEN_REPLIES=1`.
 */
import { expect, test } from "vitest";
import type { NameAction, ReviewDraft } from "../types/workspace";
import cases from "./copy.cases.json";
import replies from "./copy.replies.json";
import { decisionsFor, reviewModel, type Gesture, type Snapshot, type Word } from "./model";
import { positions } from "./positions";

type Copy = { start: number; end: number }[];

const asked = new Set<string>();
const missing = new Set<string>();
function reply<T>(...request: unknown[]): T | undefined {
  const key = JSON.stringify(request);
  asked.add(key);
  const found = (replies as Record<string, unknown>)[key];
  if (found === undefined) missing.add(key);
  return found as T | undefined;
}

/** Choices the engine refuses: the screen then says so and changes nothing. */
const refusals = new Set<string>();
function reviewOf(at: number, actions: NameAction[]) {
  const found = reply<ReviewDraft | { refused: string }>(at, actions);
  if (!found || !("refused" in found)) return found;
  refusals.add(`${at} ${found.refused} ${actions.map(action => action.action).join("+")}`);
}

const gestures = (word: Word): Gesture[] => [
  ...(["hide", "keep", "person", "place", "organization", "reopen"] as const)
    .filter(kind => word.actions[kind]).map(kind => ({ kind })),
  ...word.actions.recategorize.map(category => ({ kind: "recategorize" as const, category })),
];

/** Hides what is still asked, then compares every word with the prepared copy. */
function compare(at: number, snapshot: Snapshot, how: string, wrong: string[]) {
  let review = reviewOf(at, snapshot.actions);
  for (let turn = 0; review && turn < 3; turn++) {
    const next = reviewModel(review, snapshot).hideAll();
    if (!next) break;
    snapshot = next;
    review = reviewOf(at, snapshot.actions);
  }
  if (!review) return;
  const model = reviewModel(review, snapshot);
  if (model.questions) return void wrong.push(`${how}: a question stays open`);
  const copy = reply<Copy | { refused: string }>(at, snapshot.actions, decisionsFor(review, snapshot));
  if (!copy) return;
  if (!Array.isArray(copy)) return void wrong.push(`${how}: no copy, ${copy.refused}`);
  const offsets = positions(review.text);
  const replaced = new Uint8Array(review.text.length);
  for (const { start, end } of copy) replaced.fill(1, offsets.units[start], offsets.units[end]);
  for (const word of model.words) {
    for (const place of word.occurrences) {
      const written = review.text.slice(place.from, place.to);
      const gone = [...written.matchAll(/[\p{L}\p{N}]/gu)].every(letter => replaced[place.from + letter.index]);
      if (gone !== (place.state === "hidden")) {
        wrong.push(`${how}: "${written}" at ${place.start} is shown ${place.state}, the copy ${gone ? "hides" : "keeps"} it`);
      }
    }
  }
}

/**
 * Known before this test: a second change of category, after a first one or
 * after a declared place or organization, is offered and refused. Nothing
 * changes then, and the screen says so.
 */
const known = /(recategorize|declare_place|declare_organization)\+recategorize$/;

test("after every answer, each place is shown as the copy has it", async () => {
  const wrong: string[] = [];
  cases.forEach(({ text }, at) => {
    const none: Snapshot = { actions: [], answers: [] };
    const review = reviewOf(at, []);
    if (!review) return;
    const about = `${at} ${JSON.stringify(text.slice(0, 24))}`;
    compare(at, none, `${about}, hide all`, wrong);
    const model = reviewModel(review, none);
    for (const word of model.words) {
      for (const gesture of gestures(word)) {
        const how = `${about}, ${word.text} ${JSON.stringify(gesture)}`;
        const next = model.apply(word.id, gesture)!;
        compare(at, next, how, wrong);
        // Then every choice on the word again: hiding after keeping, going back.
        const after = reviewOf(at, next.actions);
        if (!after) continue;
        const then = reviewModel(after, next);
        const same = then.words.find(entry => entry.id === word.id);
        for (const second of same ? gestures(same) : []) {
          compare(at, then.apply(same!.id, second)!, `${how} then ${JSON.stringify(second)}`, wrong);
        }
      }
    }
  });
  await expect(`${JSON.stringify([...asked].sort(), null, 1)}\n`).toMatchFileSnapshot("./copy.requests.json");
  expect([...missing], "replies to write").toEqual([]);
  expect([...refusals].filter(refusal => !known.test(refusal))).toEqual([]);
  expect(wrong).toEqual([]);
});
