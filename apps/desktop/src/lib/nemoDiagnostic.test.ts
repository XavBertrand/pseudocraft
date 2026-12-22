import { describe, expect, it } from "vitest";
import { nemoFailureMessage } from "./nemoDiagnostic";

const failure = (extra: object) => ({
  nemo_failure: { phase: "review", reason: "review_preparation", progress: null, ...extra },
});

describe("review preparation diagnostic", () => {
  it("names the failing step and its static cause in both languages", () => {
    const error = failure({ stage: "names_review", cause: "stale_report" });
    expect(nemoFailureMessage(error, "fr")).toContain(
      "[review_preparation]. Étape : revue des noms [names_review / stale_report].",
    );
    expect(nemoFailureMessage(error, "en")).toContain(
      "Step: name review [names_review / stale_report].",
    );
  });

  it("keeps the previous message without a step and never echoes unknown values", () => {
    expect(nemoFailureMessage(failure({}), "fr")).toMatch(/\[review_preparation\]\.$/);
    for (const extra of [
      { stage: "Texte du document", cause: "stale_report" },
      { stage: "names_review", cause: "M. Exemple, 12 rue" },
      { stage: "names_review" },
    ]) {
      expect(nemoFailureMessage(failure(extra), "fr")).toMatch(/\[review_preparation\]\.$/);
    }
  });
});
