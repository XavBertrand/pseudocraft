import { expect, test } from "vitest";
import type { NameMap } from "../types/workspace";
import { draft } from "./fixtures";
import { reviewModel } from "./model";

// 200 pages of 3 000 characters and 5 000 occurrences, all invented.
test("builds and answers a 200-page review with 5 000 occurrences", () => {
  const encoder = new TextEncoder();
  let text = "";
  let bytes = 0;
  const found: { start: number; end: number }[][] = Array.from({ length: 500 }, () => []);
  const add = (part: string) => { text += part; bytes += encoder.encode(part).length; };
  for (let at = 0; at < 5000; at++) {
    add("Le bail évoqué à l’audience reste inchangé, précise la pièce jointe au dossier. " + "Voilà. ".repeat(5));
    const value = `Nom${at % 500}é`;
    const start = bytes;
    add(value);
    found[at % 500]!.push({ start, end: bytes });
    add(".\r\n");
  }
  const map: Partial<NameMap> = {
    names: found.slice(0, 200).map((occurrences, at) => ({ key: `n${at}`, original: `Nom${at}é`, pseudonym: `P${at}`,
      role: "surname", status: at % 2 ? "ask" : "auto", occurrences, parts: occurrences, attachedAutomatically: false })),
    candidates: found.slice(200, 350).map((occurrences, at) => ({ key: `c${at}`, surface: `Nom${at + 200}é`,
      reason: "capitalized_unknown", occurrences, attach: true })),
    replaced: found.slice(350).map((occurrences, at) => ({ kind: "place", original: `Nom${at + 350}é`,
      replacement: `L${at}`, occurrences, canKeep: true })),
  };
  const review = draft(text, map);
  expect(text.length).toBeGreaterThan(200 * 3000);

  const timed = <T>(work: () => T): [T, number] => {
    const from = performance.now();
    const value = work();
    return [value, performance.now() - from];
  };
  const [model, build] = timed(() => reviewModel(review, { actions: [], answers: [] }));
  const [one, gesture] = timed(() => model.apply("Nom1é", { kind: "keep" }));
  const [all, hideAll] = timed(() => model.hideAll());
  const [, rebuild] = timed(() => reviewModel(review, all!));

  expect(model.words).toHaveLength(500);
  expect(model.words.reduce((sum, word) => sum + word.occurrences.length, 0)).toBe(5000);
  expect(one!.actions).toHaveLength(1);
  expect(all!.actions).toHaveLength(100);
  console.log(`${text.length} characters: build ${build.toFixed(1)} ms, gesture ${gesture.toFixed(2)} ms, `
    + `hide all ${hideAll.toFixed(1)} ms, rebuild ${rebuild.toFixed(1)} ms`);
  // Wide enough for a loaded CI runner; the measured values are printed.
  expect(build).toBeLessThan(1000);
  expect(hideAll).toBeLessThan(1000);
});
