import type { GroupedReview } from "../types/workspace";

type Span = GroupedReview["members"][number]["span"];
const key = (span: Span) => `${span.start}:${span.end}`;

// This is a scenario count for the currently
// displayed proposals, not a measure of validation, reading, or corrections.
export function reviewEffort(groups: readonly GroupedReview[], pending: Iterable<string>,
  canUse: (span: Span, kind: GroupedReview["kind"]) => boolean) {
  const unresolved = new Set(pending);
  const scopes = groups.filter(group => !group.vetoes.length).map(group => ({
    explicit: Boolean(group.explicitSelection),
    members: new Set(group.members.filter(member => !member.vetoes.length
      && unresolved.has(key(member.span)) && canUse(member.span, group.kind)).map(member => key(member.span))),
  })).filter(group => group.members.size >= 2);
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
  return {
    pending: unresolved.size,
    collective: clean.length,
    explicit,
    contested: scopes.filter(isContested).length,
    proposed: frequencies.size,
    covered,
    isolated: unresolved.size - frequencies.size,
    minimum,
    conservative: unresolved.size - covered + clean.length,
  };
}
