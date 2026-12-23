import { expect, test } from "vitest";
import type { ReviewDraft } from "../types/workspace";
import { draft, name, question } from "./fixtures";
import { initialHistory, needsNative, record, redo, settle, undo, type History } from "./history";
import { decisionsFor, reviewModel } from "./model";

const text = "Rose, Lisières et Orvane.";
const open = draft(text, { names: [name(text, "Rose", { status: "ask" })] },
  { identifierReviews: [question(text, "Lisières"), question(text, "Orvane")] });
const automatic = { action: "automatic" as const };
const reply = (review: ReviewDraft, history: History, decisions = decisionsFor(review, history.present)) =>
  ({ review: { ...review, nameDecisions: history.present.actions }, decisions, droppedDecisions: 0 });

test("undoes and redoes whole steps, and a new step forgets the redone ones", () => {
  const start = initialHistory(open);
  expect(start.present).toEqual({ actions: [], answers: [] });
  const one = record(start, reviewModel(open, start.present).apply("Lisières", { kind: "keep" })!);
  const two = record(one, reviewModel(open, one.present).apply("Orvane", { kind: "hide" })!);
  expect(undo(two).present).toBe(one.present);
  expect(undo(undo(two)).present).toBe(start.present);
  expect(redo(undo(two)).present).toBe(two.present);
  expect(undo(start)).toBe(start);
  expect(redo(two)).toBe(two);
  expect(record(undo(two), start.present).future).toEqual([]);
  expect(needsNative(start.present, one.present)).toBe(false);
});

test("hide all is one step, and a refused call leaves the history as it was", () => {
  const start = initialHistory(open);
  const next = record(start, reviewModel(open, start.present).hideAll()!);
  expect(needsNative(start.present, next.present)).toBe(true);
  // Refused: the caller keeps `start`, which nothing has changed.
  expect(start).toEqual(initialHistory(open));
  expect(next.past).toHaveLength(1);
  expect(undo(next).present).toEqual(start.present);
});

test("forgets in this step the answers whose question the native side abandons", () => {
  const start = initialHistory(open);
  const answered = record(start, reviewModel(open, start.present).hideAll()!);
  // The reply no longer asks about Orvane.
  const after = draft(text, open.names, { identifierReviews: [open.identifierReviews![0]!] });
  const settled = settle(answered, open, decisionsFor(open, start.present),
    reply(after, answered, [automatic]));
  expect(settled.abandoned).toBe(1);
  expect(decisionsFor(after, settled.history.present)).toEqual([{ action: "separate" }]);
  expect(settled.history.past).toEqual(answered.past);
  expect(undo(settled.history).present).toEqual(start.present);
});

test("forgets an answer which was sent and came back unanswered: its question changed", () => {
  const first = record(initialHistory(open), reviewModel(open, initialHistory(open).present)
    .apply("Lisières", { kind: "keep" })!);
  const next = record(first, reviewModel(open, first.present).apply("Rose", { kind: "hide" })!);
  const sent = decisionsFor(open, first.present);
  const settled = settle(next, open, sent, reply(open, next, [automatic, automatic]));
  expect(settled.abandoned).toBe(1);
  expect(settled.history.present).toEqual({ actions: next.present.actions, answers: [] });
  // The step before still holds it.
  expect(undo(settled.history).present.answers).toHaveLength(1);
});

test("restoring a step brings back an answer whose question returns", () => {
  const split = draft(text, open.names, { identifierReviews: [open.identifierReviews![0]!] });
  const start = initialHistory(open);
  const kept = record(start, reviewModel(open, start.present).apply("Orvane", { kind: "keep" })!);
  const later = record(kept, reviewModel(open, kept.present).apply("Rose", { kind: "hide" })!);
  const gone = settle(later, open, decisionsFor(open, kept.present), reply(split, later, [automatic])).history;
  const back = undo(gone);
  // Orvane did not exist in the review which was sent, so nothing was dropped.
  const settled = settle(back, split, decisionsFor(split, gone.present), reply(open, back, [automatic, automatic]));
  expect(settled.abandoned).toBe(0);
  expect(decisionsFor(open, settled.history.present)).toEqual([automatic, { action: "keep" }]);
});

test("follows a linked identity when its index changes, and drops one which is gone", () => {
  const one = { id: 1, original: "A", pseudonym: "a", saved: true, compatible: true };
  const two = { id: 2, original: "B", pseudonym: "b", saved: true, compatible: true };
  const asked = (candidates: typeof one[]) => draft(text, {},
    { identifierReviews: [question(text, "Orvane", { candidates })] });
  const before = asked([one, two]);
  const start = initialHistory(before);
  const linked = record(start, reviewModel(before, start.present).apply("Orvane", { kind: "link", candidate: 2 })!);
  expect(decisionsFor(asked([two, one]), linked.present)).toEqual([{ action: "link", candidate: 0 }]);
  expect(decisionsFor(asked([one]), linked.present)).toEqual([automatic]);
});

test("starts from the decisions and answers a reopened review carries", () => {
  const reopened = draft(text, open.names, { identifierReviews: open.identifierReviews,
    nameDecisions: [{ action: "is_name", key: "rose" }],
    historicalEdits: { excluded: [], added: [], separated: [], mapping: [], decisions: [null, { action: "keep" }] } });
  const { present } = initialHistory(reopened);
  expect(present.actions).toEqual(reopened.nameDecisions);
  expect(decisionsFor(reopened, present)).toEqual([automatic, { action: "keep" }]);
});
