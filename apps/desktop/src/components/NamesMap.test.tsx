// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { NameDecisionResult, NameMap, ReviewDraft } from "../types/workspace";
import { NamesMap, foldedByDefault, sortCandidates } from "./NamesMap";
import { ReviewWorkspace } from "./ReviewWorkspace";
import { reviewStrings } from "./reviewStrings";

const reviewStringsAdd = reviewStrings.fr.add;

afterEach(cleanup);
const noop = () => undefined;
/** The wire form: one range per written occurrence. */
const spans = (count: number) => Array.from({ length: count }, (_, i) => ({ start: i * 10, end: i * 10 + 5 }));

// Synthetic names only.
const map: NameMap = {
  revision: "r1",
  names: [
    { key: "armand", original: "Armand", pseudonym: "Lucien", role: "given", status: "auto", occurrences: spans(3), attachedAutomatically: false },
    { key: "solvaret", original: "Solvaret", pseudonym: "Marbier", role: "surname", status: "auto", occurrences: spans(2), attachedAutomatically: false },
    { key: "solvare", original: "Solvare", pseudonym: "Marbiere", role: "surname", status: "auto", occurrences: spans(1),
      attachedTo: "solvaret", attachedAutomatically: true },
    { key: "rose", original: "Rose", pseudonym: "Iris", role: "ambivalent", status: "ask", occurrences: spans(1), attachedAutomatically: false },
  ],
  candidates: [
    { key: "brumelle", surface: "Brumelle", reason: "capitalized_unknown", occurrences: spans(9) },
    { key: "armond", surface: "Armond", reason: "near_variant", near: "armand", occurrences: spans(1) },
    { key: "vidal", surface: "Vidal", reason: "model_person_not_admitted", occurrences: spans(1) },
    { key: "cormin", surface: "Cormin", reason: "capitalized_unknown", occurrences: spans(2) },
    // Seen as a person by the model, but a common word and not a given name.
    { key: "procureur", surface: "Procureur", reason: "model_person_not_admitted", occurrences: spans(4), commonWord: true },
    // A given name which is also a common word: the engine does not flag it.
    { key: "rosalie", surface: "Rosalie", reason: "model_person_not_admitted", occurrences: spans(1), commonWord: false },
  ],
};

function show(onDecide = vi.fn(), over: Partial<Parameters<typeof NamesMap>[0]> = {}) {
  render(<NamesMap names={map} actions={[]} droppedDecisions={0} busy={false} english={false} onDecide={onDecide} {...over} />);
  return onDecide;
}

it("shows one row per component with form, previewed pseudonym, role, occurrences and attachments", () => {
  show();
  const rows = screen.getAllByRole("row").slice(1);
  expect(rows).toHaveLength(4);
  expect(within(rows[0]).getByText("Lucien").tagName).toBe("STRONG");
  expect(rows[0].textContent).toContain("Armand → Lucien");
  expect(rows[0].textContent).toContain("prénom");
  expect(rows[0].textContent).toContain("prénom3");
  expect(rows[1].textContent).toContain("nom");
  expect(rows[2].textContent).toContain("Rattaché automatiquement à « Solvaret »");
  expect(within(rows[2]).getByRole("button", { name: "Détacher" })).toBeTruthy();
  expect(within(rows[0]).queryByRole("button", { name: "Détacher" })).toBeNull();
  expect(screen.getByRole("status", { name: "" }).textContent).toBe("Noms à confirmer avant l’export : 1");
});

it("sends one call per decision with the whole list, and can undo or detach", () => {
  const onDecide = show(vi.fn(), { actions: [{ action: "is_name", key: "rose" }] });
  fireEvent.click(within(screen.getAllByRole("row")[1]).getByRole("button", { name: "Pas un nom" }));
  expect(onDecide).toHaveBeenCalledExactlyOnceWith([
    { action: "is_name", key: "rose" }, { action: "not_a_name", key: "armand" }]);
  onDecide.mockClear();
  fireEvent.click(within(screen.getAllByRole("row")[3]).getByRole("button", { name: "Détacher" }));
  expect(onDecide).toHaveBeenCalledExactlyOnceWith([
    { action: "is_name", key: "rose" }, { action: "detach", key: "solvare" }]);
  onDecide.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
  expect(onDecide).toHaveBeenCalledExactlyOnceWith([]);
});

it("shows the model's people and close spellings first and folds the rest behind a counted button", () => {
  expect(sortCandidates(map.candidates).map(item => item.surface))
    .toEqual(["Procureur", "Rosalie", "Vidal", "Armond", "Brumelle", "Cormin"]);
  const onDecide = show();
  const visible = () => screen.getAllByRole("listitem").map(item => item.textContent ?? "");
  expect(visible().map(text => text.split("le modèle")[0].split("écrit")[0].trim()).slice(0, 3)).toEqual(["Rosalie", "Vidal", "Armond"]);
  expect(visible()).toHaveLength(3);
  expect(screen.queryByText("Procureur")).toBeNull();
  expect(screen.queryByText("Brumelle")).toBeNull();
  const button = screen.getByRole("button", { name: "Voir les 3 autres mots" });
  expect(button.getAttribute("aria-expanded")).toBe("false");
  expect(onDecide).not.toHaveBeenCalled();
  fireEvent.click(button);
  const others = within(screen.getByRole("list", { name: "Autres mots" })).getAllByRole("listitem");
  expect(others.map(item => item.querySelector("strong")?.textContent)).toEqual(["Procureur", "Brumelle", "Cormin"]);
  expect(screen.getByRole("button", { name: "Masquer les autres mots" }).getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(within(others[0]).getByRole("button", { name: "C’est un nom" }));
  expect(onDecide).toHaveBeenCalledExactlyOnceWith([{ action: "is_name", key: "procureur" }]);
  fireEvent.click(screen.getByRole("button", { name: "Masquer les autres mots" }));
  expect(screen.queryByText("Brumelle")).toBeNull();
});

it("keeps a given name that is also a common word visible and folds only the common-word hits", () => {
  expect(foldedByDefault({ key: "rose", surface: "Rose", reason: "model_person_not_admitted", occurrences: [], commonWord: false })).toBe(false);
  expect(foldedByDefault({ key: "juge", surface: "Juge", reason: "model_person_not_admitted", occurrences: [], commonWord: true })).toBe(true);
  expect(foldedByDefault({ key: "juge", surface: "Juge", reason: "near_variant", occurrences: [], commonWord: true })).toBe(false);
  expect(foldedByDefault({ key: "x", surface: "X", reason: "capitalized_unknown", occurrences: [] })).toBe(true);
});

it("explains the numbered rendering only for a manual attachment to an unrelated name", () => {
  const onDecide = show();
  fireEvent.click(screen.getByRole("button", { name: "Voir les 3 autres mots" }));
  const brumelle = screen.getByLabelText("Rattacher « Brumelle » à");
  fireEvent.change(brumelle, { target: { value: "armand" } });
  expect(screen.getByRole("note").textContent).toContain("Lucien-2");
  fireEvent.click(screen.getByRole("button", { name: "Rattacher" }));
  expect(onDecide).toHaveBeenCalledExactlyOnceWith([{ action: "attach", variant: "brumelle", base: "armand" }]);
  fireEvent.change(brumelle, { target: { value: "" } });
  fireEvent.change(screen.getByLabelText("Rattacher « Armond » à"), { target: { value: "armand" } });
  expect(screen.queryByRole("note")).toBeNull();
});

it("reports dropped standard answers and blocks every decision while busy", () => {
  show(vi.fn(), { droppedDecisions: 2, busy: true });
  expect(screen.getByText(/2 réponse\(s\) à des questions standard ne s’appliquent plus/)).toBeTruthy();
  const decisions = screen.getAllByRole("button").filter(button => !/autres mots/.test(button.textContent ?? ""));
  expect(decisions.length).toBeGreaterThan(0);
  for (const button of decisions) expect((button as HTMLButtonElement).disabled).toBe(true);
});

const text = "Rose signe. Armand répond.";
const entity = { index: 0, start: 12, end: 18, category: "person" as const, source: "nemo" as const };
const reviewWith = (names: NameMap, over: Partial<ReviewDraft> = {}): ReviewDraft => ({
  token: "synthetic-token", filename: "synthetic.txt", text, entities: [entity], names,
  detectionEngine: "nemo", nemoProfile: "experimental_s2", nemoLlmEnabled: false, analysisRoute: "c11_names", ...over,
});
const props = {
  approved: null, filename: "synthetic.txt", busy: false, exporting: false, previewRequested: false, exportCancelled: false,
  error: null, conflict: null, language: "fr" as const, onLanguage: noop, onClose: noop, onApprove: noop, onBack: noop,
  onFilename: noop, onExport: noop, onResolveIssue: noop,
};

it("blocks export while a name question is open and shows the counter", () => {
  render(<ReviewWorkspace {...props} draft={reviewWith(map)}
    onPrepare={vi.fn(async (): Promise<never> => { throw Error("not required"); })} />);
  expect(screen.getByText("Noms à confirmer : 1")).toBeTruthy();
  expect((screen.getByRole("button", { name: "Aperçu avant export" }) as HTMLButtonElement).disabled).toBe(true);
  expect((screen.getByRole("button", { name: /Exporter|Publier/ }) as HTMLButtonElement | null)?.disabled ?? true).toBe(true);
});

it("replaces answers and review with the single reply and reports dropped answers", async () => {
  const resolved: NameMap = { ...map, revision: "r2", names: map.names.map(item => item.key === "rose" ? { ...item, status: "auto" as const } : item) };
  const reply: NameDecisionResult = {
    review: reviewWith(resolved, { nameDecisions: [{ action: "is_name", key: "rose" }] }),
    decisions: [], droppedDecisions: 1,
  };
  const onDecideNames = vi.fn(async () => reply);
  const { rerender } = render(<ReviewWorkspace {...props} draft={reviewWith(map)} onDecideNames={onDecideNames}
    onPrepare={vi.fn(async (): Promise<never> => { throw Error("not required"); })} />);
  fireEvent.click(within(screen.getAllByRole("row")[4]).getByRole("button", { name: "C’est un nom" }));
  await waitFor(() => expect(onDecideNames).toHaveBeenCalledOnce());
  expect(onDecideNames).toHaveBeenCalledWith([{ action: "is_name", key: "rose" }], []);
  await waitFor(() => expect(screen.getByText(/1 réponse\(s\) à des questions standard/)).toBeTruthy());
  rerender(<ReviewWorkspace {...props} draft={reply.review} onDecideNames={onDecideNames}
    onPrepare={vi.fn(async (): Promise<never> => { throw Error("not required"); })} />);
  expect(screen.getByText("Noms à confirmer : 0")).toBeTruthy();
  expect(screen.getByText("Rose est un nom".replace("Rose", "« Rose »")) ).toBeTruthy();
});

it("refuses manual identity-map edits in a names review, with a visible reason", () => {
  render(<ReviewWorkspace {...props} draft={reviewWith(map)}
    onPrepare={vi.fn(async (): Promise<never> => { throw Error("not required"); })} />);
  expect(screen.queryByText(/ne sont pas pris en charge/)).toBeNull();
  fireEvent.click(screen.getByText("Autre ajout manuel"));
  fireEvent.click(screen.getByRole("button", { name: reviewStringsAdd }));
  expect(screen.getByText(/ne sont pas pris en charge/)).toBeTruthy();
});
