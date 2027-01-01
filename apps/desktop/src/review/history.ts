/**
 * Undo and redo. Every function returns a new history and leaves the given one
 * untouched: the caller keeps the old one when the native side refuses, and
 * calls `settle` on the new one with the reply when it accepts.
 */
import type { NameAction, NameDecisionResult, ReviewDecision, ReviewDraft } from "../types/workspace";
import { answerTo, decisionFor, questionKey, type Snapshot } from "./model";

export interface History {
  past: Snapshot[];
  present: Snapshot;
  future: Snapshot[];
}

export function initialHistory(review: ReviewDraft): History {
  const answers = (review.historicalEdits?.decisions ?? []).flatMap((decision, at) => {
    const item = review.identifierReviews?.[at];
    return decision && item ? [answerTo(item, decision)] : [];
  });
  return { past: [], present: { actions: review.nameDecisions ?? [], answers }, future: [] };
}

export function record({ past, present }: History, next: Snapshot): History {
  return { past: [...past, present], present: next, future: [] };
}

export function undo(history: History): History {
  const previous = history.past.at(-1);
  if (!previous) return history;
  return { past: history.past.slice(0, -1), present: previous, future: [history.present, ...history.future] };
}

export function redo(history: History): History {
  const [next, ...future] = history.future;
  if (!next) return history;
  return { past: [...history.past, history.present], present: next, future };
}

/** Name actions live on the native side; answers alone need no call. */
export function needsNative(current: Snapshot, next: Snapshot) {
  const written = (actions: NameAction[]) => JSON.stringify(actions);
  return written(current.actions) !== written(next.actions);
}

/**
 * Align the answers of the new present on the review the native side returned.
 * `before` and `sent` are the review and the decisions of the call. An answer
 * is abandoned when its question vanished, no longer accepts it, or the native
 * side dropped it. Earlier and later steps keep theirs.
 */
export function settle(history: History, before: ReviewDraft, sent: (ReviewDecision | { action: "automatic" })[],
  result: NameDecisionResult): { history: History; abandoned: number } {
  const carried = new Map((result.review.identifierReviews ?? []).map((item, at) =>
    [questionKey(item), { item, decision: result.decisions[at]?.action ?? "automatic" }]));
  const given = new Map((before.identifierReviews ?? []).flatMap((item, at) => {
    const decision = sent[at];
    return decision && decision.action !== "automatic" ? [[questionKey(item), decision] as const] : [];
  }));
  const answers = history.present.answers.filter(answer => {
    const key = questionKey(answer);
    const now = carried.get(key);
    const decision = now && decisionFor(now.item, answer);
    if (!decision) return false;
    // Sent unchanged and not returned: the question changed under the answer.
    return !(now.decision === "automatic" && JSON.stringify(given.get(key)) === JSON.stringify(decision));
  });
  return { history: { ...history, present: { actions: history.present.actions, answers } },
    abandoned: history.present.answers.length - answers.length };
}
