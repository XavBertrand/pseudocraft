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
  const clean = scopes.filter(({ explicit, members }) =>
    !explicit && [...members].every(member => frequencies.get(member) === 1));
  const covered = clean.reduce((count, group) => count + group.members.size, 0);
  return {
    collective: clean.length,
    explicit: scopes.filter(group => group.explicit).length,
    contested: scopes.length - clean.length - scopes.filter(group => group.explicit).length,
    proposed: frequencies.size,
    covered,
    individual: unresolved.size - covered,
    potential: unresolved.size - covered + clean.length,
  };
}
