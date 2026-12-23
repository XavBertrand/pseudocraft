import { expect, test } from "vitest";
import type { ImportProgress } from "../types/workspace";
import { readingShare } from "./reading";

const event = (stage: ImportProgress["stage"], completed?: number, total?: number): ImportProgress =>
  ({ selection: { caseId: "a", viewId: 1 } as unknown as ImportProgress["selection"], importId: 1, stage, completed, total });

test("says nothing about a stage whose amount of work is unknown", () => {
  for (const stage of ["identify", "review", "ocr", "nemo", "nemo_augment"] as const)
    expect(readingShare(event(stage), true)).toBeUndefined();
  expect(readingShare(event("nemo_detect", 3, 0), false)).toBeUndefined();
  expect(readingShare(event("nemo_detect", 4, 3), false)).toBeUndefined();
});

test("gives whole percentages which follow the stages and never reach 100", () => {
  expect(readingShare(event("nemo_detect", 1, 3), false)).toBe(30);
  expect(readingShare(event("nemo_detect", 1, 3), true)).toBe(10);
  expect(readingShare(event("nemo_validate", 1, 2), true)).toBe(50);
  expect(readingShare(event("nemo_augment", 1, 1), true)).toBe(90);
  expect(readingShare(event("nemo", 1, 1), false)).toBe(95);
});
