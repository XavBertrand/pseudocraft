import type { FrontendGroupWorkload, GroupedReview } from "../types/workspace";

import { groupEligibility, groupSpanKey, type GroupEligibility, type GroupSpan } from "./groupEligibility";

// This is a scenario count for currently displayed proposals, not measured gestures.
export function reviewEffort(groups: readonly GroupedReview[], pending: Iterable<string>,
  canUse: (span: GroupSpan, kind: GroupedReview["kind"]) => boolean) {
  const unresolved = new Set(pending);
  const assessment = groupEligibility(groups, (span, kind) =>
    !unresolved.has(groupSpanKey(span)) ? "not_in_workload" : canUse(span, kind) ? undefined : "cannot_link");
  return eligibleReviewEffort(assessment, unresolved);
}

export function eligibleReviewEffort(assessment: GroupEligibility, unresolved: Set<string>) {
  const scopes = assessment.entries.filter(entry => entry.actionable).map(entry => ({
    explicit: Boolean(entry.group.explicitSelection),
    members: new Set(entry.members.map(member => groupSpanKey(member.span))),
  }));
  const frequencies = new Map<string, number>();
  for (const { members } of scopes) {
    for (const member of members) frequencies.set(member, (frequencies.get(member) ?? 0) + 1);
  }
  const isContested = ({ members }: (typeof scopes)[number]) =>
    [...members].some(member => (frequencies.get(member) ?? 0) > 1);
  const clean = scopes.filter(scope => !scope.explicit && !isContested(scope));
  const covered = clean.reduce((count, group) => count + group.members.size, 0);
  // Connected scopes may compete. Their biggest live group bounds how
  // many occurrences one decision can cover, even with explicit selection.
  // Summing these relaxed component bounds does not claim attainability.
  const unvisited = new Set(frequencies.keys());
  const bySpan = new Map<string, Set<Set<string>>>();
  for (const { members } of scopes) {
    for (const member of members) {
      const connected = bySpan.get(member) ?? new Set();
      connected.add(members);
      bySpan.set(member, connected);
    }
  }
  let minimum = unresolved.size - frequencies.size;
  const seenGroups = new Set<Set<string>>();
  for (const head of unvisited) {
    unvisited.delete(head);
    const queue = [head];
    let capacity = 1;
    for (let i = 0; i < queue.length; i++) {
      for (const members of bySpan.get(queue[i]) ?? []) {
        if (seenGroups.has(members)) continue;
        seenGroups.add(members);
        capacity = Math.max(capacity, members.size);
        for (const member of members) if (unvisited.delete(member)) queue.push(member);
      }
    }
    minimum += Math.ceil(queue.length / capacity);
  }
  const explicit = scopes.filter(group => group.explicit).length;
  const contested = scopes.filter(isContested).length;
  const pendingInUsableGroup = [...unresolved].filter(key => frequencies.has(key)).length;
  const pendingNeverProposed = [...unresolved].filter(key => !assessment.proposedKeys.has(key)).length;
  const workload: FrontendGroupWorkload = {
    pendingDistinct: unresolved.size, pendingInUsableGroup, pendingNeverProposed,
    pendingProposedButUnavailable: unresolved.size - pendingInUsableGroup - pendingNeverProposed,
    collectiveGroups: clean.length, selectionGroups: explicit, overlappingGroups: contested,
  };
  return {
    pending: unresolved.size,
    collective: clean.length,
    explicit,
    contested,
    workload,
    proposed: frequencies.size,
    covered,
    isolated: unresolved.size - frequencies.size,
    minimum,
    conservative: unresolved.size - covered + clean.length,
  };
}
