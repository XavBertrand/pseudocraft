import type { ImportProgress } from "../types/workspace";

/**
 * The share of the whole reading an event stands for, in percent, or `undefined`
 * when it says nothing about the amount of work. 100 is never given: the reading
 * screen goes away when the document is ready.
 */
export function readingShare({ stage, completed, total }: ImportProgress, withModel: boolean): number | undefined {
  const bands: Partial<Record<ImportProgress["stage"], [number, number]>> = withModel
    ? { nemo_detect: [0, 30], nemo_validate: [30, 70], nemo_augment: [70, 90] }
    : { nemo_detect: [0, 90], nemo_validate: [0, 90], nemo_augment: [0, 90] };
  // The native side reports "nemo" as one step out of one when the analysis ends.
  const band: [number, number] | undefined = stage === "nemo" ? [0, 95] : bands[stage];
  if (!band || completed === undefined || total === undefined
    || !Number.isSafeInteger(completed) || !Number.isSafeInteger(total)
    || total <= 0 || completed < 0 || completed > total) return undefined;
  return Math.floor(band[0] + (band[1] - band[0]) * completed / total);
}
