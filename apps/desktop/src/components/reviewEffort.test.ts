import { expect, test } from "vitest";
import type { GroupedReview } from "../types/workspace";
import { reviewEffort } from "./reviewEffort";
import { groupEligibility } from "./groupEligibility";

const span = (start: number) => ({ start, end: start + 1 });
const group = (id: number, indices: number[], explicitSelection = false): GroupedReview => ({
  id, kind: "person", vetoes: [], explicitSelection,
  members: indices.map(index => ({ span: span(index), vetoes: [] })),
});
const pending = (count: number) => Array.from({ length: count }, (_, i) => `${i}:${i+1}`);
test("50 standard occurrences need one confirmation in both scenarios", () => {
  const members = Array.from({ length: 50 }, (_, i) => i);
  expect(reviewEffort([group(1, members)], pending(50), () => true)).toMatchObject({
    pending: 50, collective: 1, proposed: 50, isolated: 0, minimum: 1, conservative: 1,
  });
  expect(reviewEffort([group(1, members, true)], pending(50), () => true)).toMatchObject({
    pending: 50, collective: 0, explicit: 1, proposed: 50, isolated: 0, minimum: 1, conservative: 50,
  });
});

test("overlapping groups neither cover an occurrence twice nor promise a joint confirmation", () => {
  expect(reviewEffort([group(1, [0,1,2]), group(2, [1,2,3], true)], pending(5), () => true)).toMatchObject({
    pending: 5, collective: 0, explicit: 1, contested: 2, proposed: 4, covered: 0,
    isolated: 1, minimum: 3, conservative: 5,
  });
});


test("overlap still counts when both groups require explicit selection", () => {
  expect(reviewEffort([group(1, [0, 1, 1], true), group(2, [1, 2], true)], pending(4), () => true))
    .toMatchObject({ pending: 4, explicit: 2, contested: 2, proposed: 3, isolated: 1, minimum: 3, conservative: 4 });
});

test("distinct proposed span output reconciles vetoes, category, and incompatible duplicate memberships", () => {
  const pure = group(1, [0, 1, 2]);
  pure.members[2].vetoes = ["NonExactNativeRange", "CompetingDecision"];
  const alternative = group(2, [1, 3]);
  alternative.vetoes = ["CompetingSurnameOwners"];
  const singleton = group(3, [4, 5]);
  singleton.kind = "organization";
  const duplicate = group(4, [6, 6, 7]);
  duplicate.members[0].vetoes = ["CompetingDecision"];
  const result = groupEligibility([pure, alternative, singleton, duplicate], (span, kind) =>
    kind === "organization" && span.start === 5 ? "category_mismatch" : undefined);
  expect(result.entries.map(entry => entry.members.map(m => m.span.start))).toEqual([[0, 1], [], [], []]);
  expect(result.totals).toMatchObject({
    proposedGroups: 4, proposedDistinct: 8, actionableGroups: 1, coveredDistinct: 2, notCoveredDistinct: 6,
    exclusive: { actionable: 2, global_veto: 1, member_veto: 2, ui_ineligible: 1, fewer_than_two_eligible: 2 },
    cumulative: {
      "global:CompetingSurnameOwners": 2, "member:CompetingDecision": 2,
      "member:NonExactNativeRange": 1, "ui:category_mismatch": 1, "ui:fewer_than_two_eligible": 2,
    },
  });
});


test("separates pending exclusions from genuinely isolated spans", () => {
  const vetoed = { ...group(2, [1, 2, 4]), vetoes: ["CompetingSurnameOwners"] };
  expect(reviewEffort([group(1, [0, 1]), vetoed], pending(4), () => true).workload).toEqual({
    pendingDistinct: 4, pendingInUsableGroup: 2, pendingProposedButUnavailable: 1,
    pendingNeverProposed: 1, collectiveGroups: 1, selectionGroups: 0, overlappingGroups: 0,
  });
});
