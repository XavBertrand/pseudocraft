import { expect, test } from "vitest";
import type { GroupedReview } from "../types/workspace";
import { reviewEffort } from "./reviewEffort";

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
  expect(reviewEffort([group(1, [0,1,2]), group(2, [1,2,3], true)], pending(5), () => true)).toEqual({
    pending: 5, collective: 0, explicit: 1, contested: 2, proposed: 4, covered: 0,
    isolated: 1, minimum: 3, conservative: 5,
  });
});


test("overlap still counts when both groups require explicit selection", () => {
  expect(reviewEffort([group(1, [0, 1, 1], true), group(2, [1, 2], true)], pending(4), () => true))
    .toMatchObject({ pending: 4, explicit: 2, contested: 2, proposed: 3, isolated: 1, minimum: 3, conservative: 4 });
});
