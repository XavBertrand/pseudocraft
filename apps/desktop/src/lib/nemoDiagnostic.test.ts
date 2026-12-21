import { describe, expect, it } from "vitest";
import { nemoFailureMessage } from "./nemoDiagnostic";

const failure = (extra: object) => ({
  nemo_failure: { phase: "review", reason: "review_preparation", progress: null, ...extra },
});

describe("review preparation diagnostic", () => {
  it("names the failing step and its static cause in both languages", () => {
    const error = failure({ stage: "hybrid_standard_review", cause: "stale_report" });
    expect(nemoFailureMessage(error, "fr")).toContain(
      "[review_preparation]. Étape : revue standard hybride [hybrid_standard_review / stale_report].",
    );
    expect(nemoFailureMessage(error, "en")).toContain(
      "Step: hybrid standard review [hybrid_standard_review / stale_report].",
    );
  });

  it("keeps the previous message without a step and never echoes unknown values", () => {
    expect(nemoFailureMessage(failure({}), "fr")).toMatch(/\[review_preparation\]\.$/);
    for (const extra of [
      { stage: "Texte du document", cause: "stale_report" },
      { stage: "lexical_plan", cause: "M. Exemple, 12 rue" },
      { stage: "lexical_plan" },
    ]) {
      expect(nemoFailureMessage(failure(extra), "fr")).toMatch(/\[review_preparation\]\.$/);
    }
  });
});
