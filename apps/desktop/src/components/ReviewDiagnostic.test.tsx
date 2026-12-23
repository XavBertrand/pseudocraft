// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ApprovedReview } from "../types/workspace";
import { ReviewWorkspace } from "./ReviewWorkspace";

const dialogMethods = Object.getOwnPropertyDescriptors(HTMLDialogElement.prototype);
beforeEach(() => {
  Object.defineProperties(HTMLDialogElement.prototype, {
    showModal: { configurable: true, value(this: HTMLDialogElement) { this.setAttribute("open", ""); } },
    close: { configurable: true, value(this: HTMLDialogElement) { this.removeAttribute("open"); } },
  });
});
afterEach(() => {
  cleanup();
  for (const name of ["showModal", "close"] as const) {
    const descriptor = dialogMethods[name];
    if (descriptor) Object.defineProperty(HTMLDialogElement.prototype, name, descriptor);
    else Reflect.deleteProperty(HTMLDialogElement.prototype, name);
  }
});
const noop = () => undefined;
const aggregate = () => screen.getByRole("button", { name: "Exporter le diagnostic JSON" });
const trace = () => screen.getByRole("button", { name: "Exporter la trace détaillée locale" });
const approved: ApprovedReview = { token: "synthetic-token", filename: "synthetic.txt", substitutions: 1, text: "Aperçu fictif." };

function setup(onSaveDiagnostic?: (advanced?: boolean) => Promise<boolean>, busy = false) {
  function view(preview: ApprovedReview | null) {
    return <ReviewWorkspace draft={{
      token: "synthetic-token", filename: "synthetic.txt", text: "Témoin synthétique.", entities: [],
      detectionEngine: "nemo", nemoProfile: "experimental_s2", nemoLlmEnabled: false,
    }} approved={preview} filename="synthetic.txt" busy={busy} exporting={false}
      previewRequested={Boolean(preview)} exportCancelled={false} error={null} conflict={null}
      language="fr" onLanguage={noop} onClose={noop} onApprove={noop} onBack={noop}
      onFilename={noop} onExport={noop} onResolveIssue={noop} onSaveDiagnostic={onSaveDiagnostic} />;
  }
  const result = render(view(null));
  return () => result.rerender(view(approved));
}

it("exports only aggregate counts when the aggregate button is clicked", async () => {
  const save = vi.fn(async () => true);
  setup(save);
  expect(save).not.toHaveBeenCalled();
  expect(screen.getByRole("group", { name: "Exports du diagnostic" }).contains(aggregate())).toBe(true);
  fireEvent.click(aggregate());
  expect(save).toHaveBeenCalledExactlyOnceWith(false, {
    reviewEditingView: true, workload: { pendingDistinct: 0, pendingInUsableGroup: 0, pendingNeverProposed: 0,
      pendingProposedButUnavailable: 0, collectiveGroups: 0, selectionGroups: 0, overlappingGroups: 0 }, proposedGroups: 0, proposedDistinct: 0, actionableGroups: 0, coveredDistinct: 0,
    notCoveredDistinct: 0, exclusive: Array(5).fill(0), globalReasons: Array(18).fill(0),
    memberReasons: Array(18).fill(0), uiReasons: Array(12).fill(0),
  });
  expect(await screen.findByText("Diagnostic enregistré.")).toBeTruthy();
});
it("does not expose either export outside the supported native action", () => {
  setup();
  expect(screen.queryByRole("group", { name: "Exports du diagnostic" })).toBeNull();
});
it("requires confirmation for the position-bearing trace, and cancellation never calls native", async () => {
  const save = vi.fn(async (_advanced?: boolean) => true);
  setup(save);
  fireEvent.click(trace());
  const warning = screen.getByRole("dialog", { name: "Trace détaillée locale" });
  expect(within(warning).getByText(/Trace confidentielle/)).toBeTruthy();
  expect(save).not.toHaveBeenCalled();
  fireEvent.click(within(warning).getByRole("button", { name: "Annuler l’export" }));
  expect(save).not.toHaveBeenCalled();
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.click(trace());
  fireEvent.click(screen.getByRole("button", { name: "Continuer vers l’enregistrement" }));
  expect(save).toHaveBeenCalledExactlyOnceWith(true);
  expect(await screen.findByText("Diagnostic enregistré.")).toBeTruthy();
});
it("keeps both action-bar exports available after preview approval", async () => {
  const save = vi.fn(async (_advanced?: boolean) => false);
  setup(save)();
  fireEvent.click(aggregate());
  await vi.waitFor(() => expect((trace() as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(trace());
  expect(screen.getByText(/L’aperçu validé et les ajouts de sécurité sont inclus/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Continuer vers l’enregistrement" }));
  await vi.waitFor(() => expect((aggregate() as HTMLButtonElement).disabled).toBe(false));
  expect(save.mock.calls).toEqual([[false, expect.objectContaining({ reviewEditingView: false, proposedDistinct: 0 })], [true]]);
});
it("serializes the two native save actions while one dialogue is pending", async () => {
  let finish!: (value: boolean) => void;
  const save = vi.fn(() => new Promise<boolean>(resolve => { finish = resolve; }));
  setup(save);
  fireEvent.click(aggregate());
  expect((aggregate() as HTMLButtonElement).disabled).toBe(true);
  expect((trace() as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(trace());
  expect(save).toHaveBeenCalledTimes(1);
  finish(false);
  await vi.waitFor(() => expect((trace() as HTMLButtonElement).disabled).toBe(false));
});

it("offers a local documentary link without offering link-all for the same spelling", () => {
  const candidate = { id: 8, original: "Abel Varmont", pseudonym: "Luc Dorval",
    compatible: true, saved: false, individualOnly: true };
  const text = "M. Varmont signe. M. Varmont répond.";
  const occurrences = [...text.matchAll(/Varmont/g)].map(match => ({
    start: match.index, end: match.index + match[0].length, category: "person" as const,
    reason: "ambiguous_identity" as const, candidates: [candidate],
  }));
  render(<ReviewWorkspace draft={{
    token: "synthetic-token", filename: "synthetic.txt", text, entities: [],
    identifierReviews: occurrences, detectionEngine: "nemo", nemoProfile: "experimental_s2",
    nemoLlmEnabled: false,
  }} approved={null} filename="synthetic.txt" busy={false} exporting={false}
    previewRequested={false} exportCancelled={false} error={null} conflict={null}
    language="fr" onLanguage={noop} onClose={noop} onApprove={noop} onBack={noop}
    onFilename={noop} onExport={noop} onResolveIssue={noop}
    onPrepare={vi.fn(async (): Promise<never> => { throw Error("not required to review"); })} />);
  fireEvent.click(screen.getByRole("button", { name: "À décider (2)" }));
  expect(screen.getByRole("button", { name: /Associer à Abel Varmont/ })).toBeTruthy();
  expect(screen.queryByText("Voir les 2 occurrences compatibles")).toBeNull();
  expect(screen.queryByRole("button", { name: /Associer.*2 occurrences/ })).toBeNull();
});
