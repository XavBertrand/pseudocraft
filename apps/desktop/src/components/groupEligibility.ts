import type { FrontendGroupProjection, FrontendGroupWorkload, GroupedReview } from "../types/workspace";

export type GroupSpan = GroupedReview["members"][number]["span"];
export type GroupKind = GroupedReview["kind"];
export type UiGroupBlock = "missing_row" | "not_pending" | "no_decision" | "cannot_link"
  | "detached" | "already_linked" | "structural_replacement" | "structural_category"
  | "category_mismatch" | "not_in_workload" | "group_action_unavailable";
export const groupSpanKey = ({ start, end }: GroupSpan) => `${start}:${end}`;
type Member = GroupedReview["members"][number];

const KNOWN_RUST_VETOES = new Set([
  "DocumentaryVariantOnly", "MixedOrIneligibleMember", "ConflictingLegalForms",
  "DistinctDirectlyBoundVerifiedSiren", "DocumentaryDistinctness", "ExistingExactActivePeer",
  "NonExactNativeRange", "BoundaryOrProtection", "OverlappingReview", "CompetingDecision",
  "UnresolvedFamilyRole", "ConflictingFamilyRole", "ConflictingCivilTitles", "ExplicitCoordination",
  "CompetingSurnameOwners", "ActivePeerSameGraphy", "TooFewEligible",
]);
const safeVeto = (veto: string) => KNOWN_RUST_VETOES.has(veto) ? veto : "OtherRustVeto";

export function groupEligibility(groups: readonly GroupedReview[],
  uiBlock: (span: GroupSpan, kind: GroupKind) => UiGroupBlock | readonly UiGroupBlock[] | undefined) {
  const membersBySpan = new Map<string, Set<string>>();
  const covered = new Set<string>();
  const entries = groups.map(group => {
    const eligible = new Map<string, Member>();
    const candidates = new Map<string, { member: Member; reasons: Set<string> }[]>();
    const groupVetoes = new Set(group.vetoes.map(safeVeto));
    for (const member of group.members) {
      const key = groupSpanKey(member.span);
      const reasons = new Set([
        ...Array.from(groupVetoes, veto => `global:${veto}`),
        ...member.vetoes.map(veto => `member:${safeVeto(veto)}`),
      ]);
      const frontend = uiBlock(member.span, group.kind);
      for (const reason of typeof frontend === "string" ? [frontend] : frontend ?? []) {
        reasons.add(`ui:${reason}`);
      }
      const sameSpan = candidates.get(key) ?? [];
      sameSpan.push({ member, reasons });
      candidates.set(key, sameSpan);
    }
    for (const [key, sameSpan] of candidates) {
      // A repeated span cannot outweigh an ineligible copy.
      if (sameSpan.every(({ reasons }) => !reasons.size)) eligible.set(key, sameSpan[0].member);
    }
    const actionable = eligible.size >= (group.draftTarget ? 1 : 2);
    for (const [key, sameSpan] of candidates) {
      const combined = membersBySpan.get(key) ?? new Set<string>();
      for (const { reasons } of sameSpan) for (const reason of reasons) combined.add(reason);
      if (eligible.has(key)) {
        if (actionable) covered.add(key);
        else combined.add("ui:fewer_than_two_eligible");
      }
      membersBySpan.set(key, combined);
    }
    return { group, actionable, members: actionable ? [...eligible.values()] : [] };
  });
  const primary: Record<string, number> = {};
  const cumulative: Record<string, number> = {};
  // Exclusive cause families are ordered by authority. Specific reasons within
  // a family are deliberately cumulative, not arbitrarily ordered.
  for (const [key, reasons] of membersBySpan) {
    for (const reason of reasons) cumulative[reason] = (cumulative[reason] ?? 0) + 1;
    const outcome = covered.has(key) ? "actionable"
      : [...reasons].some(reason => reason.startsWith("global:")) ? "global_veto"
      : [...reasons].some(reason => reason.startsWith("member:")) ? "member_veto"
      : [...reasons].some(reason => reason !== "ui:fewer_than_two_eligible") ? "ui_ineligible"
      : "fewer_than_two_eligible";
    primary[outcome] = (primary[outcome] ?? 0) + 1;
  }
  return {
    entries,
    proposedKeys: new Set(membersBySpan.keys()),
    totals: {
      proposedGroups: groups.length,
      proposedDistinct: membersBySpan.size,
      actionableGroups: entries.filter(entry => entry.actionable).length,
      coveredDistinct: covered.size,
      notCoveredDistinct: membersBySpan.size - covered.size,
      exclusive: Object.fromEntries(Object.entries(primary).sort()),
      cumulative: Object.fromEntries(Object.entries(cumulative).sort()),
    },
  };
}

export type GroupEligibility = ReturnType<typeof groupEligibility>;

const EXCLUSIVE = ["actionable", "global_veto", "member_veto", "ui_ineligible", "fewer_than_two_eligible"] as const;
const VETOES = [...KNOWN_RUST_VETOES, "OtherRustVeto"];
const UI_BLOCKS = [
  "missing_row", "not_pending", "no_decision", "cannot_link", "detached", "already_linked",
  "structural_replacement", "structural_category", "category_mismatch", "not_in_workload",
  "group_action_unavailable", "fewer_than_two_eligible",
] as const;
export function diagnosticGroupProjection({ totals }: GroupEligibility, reviewEditingView: boolean, workload?: FrontendGroupWorkload): FrontendGroupProjection {
  return {
    reviewEditingView,
    ...(workload && { workload }),
    proposedGroups: totals.proposedGroups,
    proposedDistinct: totals.proposedDistinct,
    actionableGroups: totals.actionableGroups,
    coveredDistinct: totals.coveredDistinct,
    notCoveredDistinct: totals.notCoveredDistinct,
    exclusive: EXCLUSIVE.map(key => totals.exclusive[key] ?? 0),
    globalReasons: VETOES.map(reason => totals.cumulative[`global:${reason}`] ?? 0),
    memberReasons: VETOES.map(reason => totals.cumulative[`member:${reason}`] ?? 0),
    uiReasons: UI_BLOCKS.map(reason => totals.cumulative[`ui:${reason}`] ?? 0),
  };
}
