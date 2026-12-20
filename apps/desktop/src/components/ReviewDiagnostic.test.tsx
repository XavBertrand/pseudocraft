// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ReviewWorkspace } from "./ReviewWorkspace";

afterEach(cleanup);
const noop = () => undefined;

function setup(onSaveDiagnostic?: (advanced?: boolean) => Promise<boolean>) {
  render(<ReviewWorkspace draft={{
    token: "synthetic-token", filename: "synthetic.txt", text: "Témoin synthétique.", entities: [],
    detectionEngine: "nemo", nemoProfile: "experimental_s2", nemoLlmEnabled: false,
  }} approved={null} filename="synthetic.txt" busy={false} exporting={false}
    previewRequested={false} exportCancelled={false} error={null} conflict={null}
    language="fr" onLanguage={noop} onClose={noop} onApprove={noop} onBack={noop}
    onFilename={noop} onExport={noop} onResolveIssue={noop} onSaveDiagnostic={onSaveDiagnostic} />);
}
it("does not export diagnostics until an explicit click", async () => {
  const save = vi.fn(async () => true);
  setup(save);
  expect(save).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Diagnostic local de la revue"));
  fireEvent.click(screen.getByRole("button", { name: "Enregistrer le diagnostic JSON" }));
  expect(save).toHaveBeenCalledExactlyOnceWith();
  expect(await screen.findByText("Diagnostic enregistré.")).toBeTruthy();
});
it("does not expose the diagnostic outside the supported native action", () => {
  setup();
  expect(screen.queryByText("Diagnostic local de la revue")).toBeNull();
});

it("requires a separate opt-in for the position-bearing local trace", async () => {
  const save = vi.fn(async (_advanced?: boolean) => true);
  setup(save);
  fireEvent.click(screen.getByText("Diagnostic local de la revue"));
  const detailed = screen.getByRole("checkbox", { name: "Inclure la trace détaillée locale" }) as HTMLInputElement;
  expect(detailed.checked).toBe(false);
  fireEvent.click(detailed);
  expect(save).not.toHaveBeenCalled();
  expect(screen.getByText(/Trace confidentielle/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Enregistrer le diagnostic JSON" }));
  expect(save).toHaveBeenCalledExactlyOnceWith(true);
  expect(await screen.findByText("Diagnostic enregistré.")).toBeTruthy();
});
