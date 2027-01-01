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
import { wordKinds } from "./categories";
import cases from "./copy.cases.json";
import replies from "./copy.replies.json";
import { decisionsFor, reviewModel, type Gesture, type Snapshot, type Word } from "./model";
import { positions } from "./positions";
import { exactMarks } from "./view";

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
  ...(["hide", "keep", "leave", "reopen"] as const)
    .filter(kind => kind === "leave" ? word.actions.leave : word.actions[kind]).map(kind => ({ kind })),
  ...wordKinds.filter(category => category !== word.kind).map(category => ({ kind: "category" as const, category })),
];

/** What the menu of a word must offer, whatever the word. */
function missingFrom(word: Word) {
  const { hide, keep, leave } = word.actions;
  return [
    word.state !== "hidden" && !hide && "hide",
    (word.state === "hidden" || word.state === "question") && !keep && !leave && !word.compound.length && "leave",
    !word.occurrences.length && "a place",
  ].filter(Boolean);
}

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
  // In the exact copy every replacement leads to a word, so it can be changed.
  const exact = exactMarks(review.text, model.words,
    copy.map(range => ({ ...range, category: "person" as const, replacement: "X" })));
  if (!exact) wrong.push(`${how}: no exact copy`);
  else for (const mark of exact) if (!mark.word) wrong.push(`${how}: a replacement at ${mark.from} opens nothing`);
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
      wrong.push(...missingFrom(word).map(what => `${about}, ${word.text}: no ${what}`));
      for (const gesture of gestures(word)) {
        const how = `${about}, ${word.text} ${JSON.stringify(gesture)}`;
        const next = model.apply(word.id, gesture);
        if (!next) {
          wrong.push(`${how}: offered, and nothing to send`);
          continue;
        }
        compare(at, next, how, wrong);
        // Then every choice on the word again: hiding after keeping, going back.
        const after = reviewOf(at, next.actions);
        if (!after) continue;
        const then = reviewModel(after, next);
        const same = then.words.find(entry => entry.occurrences.some(place =>
          word.occurrences.some(before => before.start < place.end && place.start < before.end)));
        if (!same) {
          wrong.push(`${how}: the word is gone from the screen`);
          continue;
        }
        wrong.push(...missingFrom(same).map(what => `${how}: then no ${what}`));
        if (gesture.kind === "hide" && same.state !== "hidden") wrong.push(`${how}: then ${same.state}`);
        // A part of a compound name stays hidden with it, and a word which is no
        // name after all may be asked about: the screen says both.
        if ((gesture.kind === "keep" || gesture.kind === "leave") && same.state !== "visible" && same.state !== "oubli"
          && !same.compound.length && !(same.state === "question" && same.actions.keep)) {
          wrong.push(`${how}: then ${same.state} ${JSON.stringify(same)}`);
        }
        if (gesture.kind === "category" && (same.state !== "hidden" || same.kind !== gesture.category)) {
          wrong.push(`${how}: then ${same.state} ${same.kind}`);
        }
        // Then going back, and the other way round; categories follow each other once.
        const second = gestures(same).filter(second => second.kind !== "category"
          || gesture.kind === "category" && second.category === "other");
        for (const second_ of second) {
          const last = then.apply(same.id, second_);
          if (last) compare(at, last, `${how} then ${JSON.stringify(second_)}`, wrong);
          else wrong.push(`${how} then ${JSON.stringify(second_)}: nothing to send`);
        }
      }
    }
  });
  await expect(`${JSON.stringify([...asked].sort(), null, 1)}\n`).toMatchFileSnapshot("./copy.requests.json");
  expect([...missing], "replies to write").toEqual([]);
  expect.soft([...refusals], "every offered choice is accepted").toEqual([]);
  expect(wrong).toEqual([]);
});
