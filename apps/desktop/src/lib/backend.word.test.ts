import { expect, it } from "vitest";
import { messageFor } from "./backend";

it("names Word when the build which refused the file accepts it", () => {
  expect(messageFor("unsupported_document", "", true)).toContain(".docx");
  expect(messageFor("unsupported_document", "", true, "en")).toContain(".docx");
  // A build without the review by name keeps the earlier sentence.
  expect(messageFor("unsupported_file", "", true)).not.toContain("Word");
});
