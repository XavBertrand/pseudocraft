/** Rules of a names review shared by the current screens and the new model. */
import type { NameAction, NameCandidate, PendingOccurrence, ReviewDecision } from "../types/workspace";

const subject = (action: NameAction) => action.action === "attach" ? action.variant
  : "key" in action ? action.key : undefined;

/**
 * One decision per name: a new one replaces the earlier one, which the native
 * side would refuse to stack. A rejected name keeps no attachment to it.
 */
export function withAction(actions: NameAction[], action: NameAction): NameAction[] {
  return [...actions.filter(earlier => subject(action) === undefined
    || subject(earlier) !== subject(action)
      && !(action.action === "not_a_name" && earlier.action === "attach" && earlier.base === action.key)), action];
}

/** The protective answer proposed for a standard question. */
export function proposedAnswer(item: PendingOccurrence): ReviewDecision {
  if (item.reason === "identifier") return { action: "substitute" };
  return item.canMaskAmbiguousPerson === true ? { action: "mask_ambiguous_person" } : { action: "separate" };
}

/** Candidates the model flagged first, then close spellings, then bare capitals. */
const rank: Record<NameCandidate["reason"], number> = {
  model_person_not_admitted: 0, near_variant: 1, capitalized_unknown: 2,
};

/**
 * Shown at once: what the model saw as a person, and spellings close to an
 * admitted name. Folded behind a button, never filtered out: unknown capitalized
 * words, and a word the model saw as a person which is a common word and not a
 * given name ("procureur", "juge"). A given name which is also a common word
 * ("Rose") stays visible.
 */
export function foldedByDefault(candidate: NameCandidate): boolean {
  return candidate.reason === "capitalized_unknown"
    || (candidate.reason === "model_person_not_admitted" && candidate.commonWord === true);
}

export function sortCandidates(candidates: NameCandidate[]): NameCandidate[] {
  return [...candidates].sort((a, b) => rank[a.reason] - rank[b.reason]
    || b.occurrences.length - a.occurrences.length || a.surface.localeCompare(b.surface));
}
