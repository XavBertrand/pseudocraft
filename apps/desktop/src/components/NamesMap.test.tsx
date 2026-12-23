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
    { key: "armand", original: "Armand", pseudonym: "Lucien", role: "given", status: "auto", occurrences: spans(3), parts: spans(3), attachedAutomatically: false },
    { key: "solvaret", original: "Solvaret", pseudonym: "Marbier", role: "surname", status: "auto", occurrences: spans(2), parts: spans(2), attachedAutomatically: false },
    { key: "solvare", original: "Solvare", pseudonym: "Marbiere", role: "surname", status: "auto", occurrences: spans(1), parts: spans(1),
      attachedTo: "solvaret", attachedAutomatically: true },
    { key: "rose", original: "Rose", pseudonym: "Iris", role: "ambivalent", status: "ask", occurrences: spans(1), parts: spans(1), attachedAutomatically: false },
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
  fireEvent.click(within(others[0]).getByRole("button", { name: "C’est une personne" }));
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

it("lets the user answer every kind of standard question of a names review with the actions the screen offers", async () => {
  const body = "Mme Alba signe. Bureau Corvé. M. Dorian. Mme Eglantine. Service 4521. Tel 01.23.45.67.89.";
  const at = (word: string) => ({ start: body.indexOf(word), end: body.indexOf(word) + word.length });
  const compatible = { id: 1, original: "Eglantine", pseudonym: "Iris", saved: false, compatible: true };
  const questions = [
    { ...at("4521"), category: "sensitive_data" as const, reason: "identifier" as const, candidates: [] },
    { ...at("Corvé"), category: "organization" as const, reason: "ambiguous_identity" as const, candidates: [] },
    { ...at("Dorian"), category: "person" as const, reason: "identity_conflict" as const, candidates: [], canMaskAmbiguousPerson: true },
    { ...at("Eglantine"), category: "person" as const, reason: "ambiguous_identity" as const, candidates: [compatible] },
  ];
  const phone = { index: 0, ...at("01.23.45.67.89"), category: "phone_number" as const, source: "rule" as const };
  render(<ReviewWorkspace {...props} draft={{ ...reviewWith(map), text: body, entities: [phone], identifierReviews: questions, names: { ...map, names: [] } }}
    onPrepare={vi.fn(async (): Promise<never> => { throw "review_required"; })} />);
  for (let left = questions.length; left > 0; left--) {
    expect(screen.getByRole("button", { name: `Décisions (${left})` })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: `Décisions (${left})` }));
    const card = document.getElementById("review-inline-decision")!;
    const actions = within(card).getAllByRole("button").filter(button => !(button as HTMLButtonElement).disabled
      && !/Conserver en clair/.test(button.textContent ?? ""));
    expect(actions.length, `question ${questions.length - left} has no usable action`).toBeGreaterThan(0);
    fireEvent.click(actions[0]);
  }
  expect(screen.getByRole("button", { name: "Décisions (0)" })).toBeTruthy();
});

it("answers a whole category in one confirmed action with a single native check, never across categories", async () => {
  const body = "Service 1111. Service 2222. Service 3333. Bureau Corvé. Bureau Marlet.";
  const at = (word: string) => ({ start: body.indexOf(word), end: body.indexOf(word) + word.length });
  const numbers = ["1111", "2222", "3333"].map(word => ({ ...at(word), category: "sensitive_data" as const, reason: "identifier" as const, candidates: [] }));
  const orgs = ["Corvé", "Marlet"].map(word => ({ ...at(word), category: "organization" as const, reason: "ambiguous_identity" as const, candidates: [] }));
  const onPrepare = vi.fn(async (): Promise<never> => { throw "review_required"; });
  const onDecideNames = vi.fn();
  render(<ReviewWorkspace {...props} draft={{ ...reviewWith({ ...map, names: [] }), text: body, entities: [], identifierReviews: [...numbers, ...orgs] }}
    onPrepare={onPrepare} onDecideNames={onDecideNames} />);
  expect(screen.queryByRole("button", { name: /toutes catégories/i })).toBeNull();
  await waitFor(() => expect(onPrepare).toHaveBeenCalled());
  await new Promise(resolve => setTimeout(resolve, 500));
  const before = onPrepare.mock.calls.length;
  fireEvent.click(screen.getByRole("button", { name: "Appliquer la proposition à toutes (3)" }));
  expect(screen.getByRole("alertdialog").textContent).toContain("3 question(s)");
  expect(onPrepare.mock.calls.length).toBe(before);
  fireEvent.click(screen.getByRole("button", { name: "Confirmer (3)" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "Décisions (2)" })).toBeTruthy());
  await new Promise(resolve => setTimeout(resolve, 500));
  expect(onPrepare.mock.calls.length).toBe(before + 1);
  expect(onDecideNames).not.toHaveBeenCalled();
  // The organizations are untouched and keep their own group.
  fireEvent.click(screen.getByRole("button", { name: "Laisser en clair toutes (2)" }));
  expect(screen.getByRole("alertdialog").textContent).toContain("2 valeur(s)");
  expect(screen.getByRole("alertdialog").textContent).toContain("en clair");
  fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
  expect(screen.getByRole("button", { name: "Décisions (2)" })).toBeTruthy();
});

it("moves focus to the decision shown in line by the identity map when « Décisions » is used", async () => {
  const body = "Mme Alba signe. Bureau Corvé répond.";
  const at = (word: string) => ({ start: body.indexOf(word), end: body.indexOf(word) + word.length });
  const question = { ...at("Alba"), category: "person" as const, reason: "identity_conflict" as const, candidates: [], canMaskAmbiguousPerson: true };
  const onPrepare = vi.fn(async (): Promise<never> => { throw "review_required"; });
  render(<ReviewWorkspace {...props} draft={{ ...reviewWith(map), names: undefined, text: body, entities: [], identifierReviews: [question] }}
    onPrepare={onPrepare} />);
  await waitFor(() => expect(onPrepare).toHaveBeenCalled());
  fireEvent.click(screen.getByRole("button", { name: "Décisions (1)" }));
  const inline = document.getElementById("review-inline-decision");
  expect(inline).toBeTruthy();
  expect(inline!.tagName).not.toBe("SECTION"); // the identity map's own in-line group, not the card
  await waitFor(() => expect(document.activeElement).toBe(inline));
});

/** A names draft with one automatic phone row and standard questions, as the desktop sends it. */
function phoneDraft() {
  const body = "Tél : 09.12.34.56.78. Service 7348. Service 4521.";
  const at = (word: string) => ({ start: body.indexOf(word), end: body.indexOf(word) + word.length });
  const phone = { index: 0, ...at("09.12.34.56.78"), category: "phone_number" as const, source: "rule" as const, group: 0, pseudonym: "00.25.26.80.88" };
  const questions = ["7348", "4521"].map(word => ({ ...at(word), category: "sensitive_data" as const, reason: "identifier" as const, candidates: [] }));
  const replacement = { ...at("09.12.34.56.78"), category: "phone_number" as const, replacement: "00.25.26.80.88" };
  // The preparation also returns the replacement of each answered question.
  const answered = ["7348", "4521"].map((word, i) => ({ ...at(word), category: "sensitive_data" as const, replacement: `${7000 + i}` }));
  const draft = { ...reviewWith({ ...map, names: [] }), text: body, entities: [phone], identifierReviews: questions };
  return { draft, replacement, answered, questions };
}

it("never leaves an automatic row without a replacement once every question is answered through the screen", async () => {
  const { draft, replacement, answered } = phoneDraft();
  const onPrepare = vi.fn(async (edits: { decisions?: { action: string }[] }): Promise<{ prepared: { stamp: string; replacements: (typeof replacement | typeof answered[number])[] } }> => {
    if (edits.decisions?.some(item => item.action === "automatic")) throw "review_required";
    return { prepared: { stamp: "s", replacements: [replacement, ...answered] } };
  });
  render(<ReviewWorkspace {...props} draft={draft} onPrepare={onPrepare as never} />);
  for (let left = 2; left > 0; left--) {
    fireEvent.click(screen.getByRole("button", { name: `Décisions (${left})` }));
    const card = document.getElementById("review-inline-decision")!;
    const action = within(card).getAllByRole("button").find(button => /Remplacer/.test(button.textContent ?? ""))!;
    fireEvent.click(action);
    await waitFor(() => expect(onPrepare).toHaveBeenCalled());
  }
  await waitFor(() => expect(onPrepare.mock.lastCall![0].decisions).toEqual([{ action: "substitute" }, { action: "substitute" }]));
  await waitFor(() => expect(screen.queryByText(/Aucune substitution disponible/)).toBeNull());
  expect(screen.queryByText(/Remplacement non vérifié/)).toBeNull();
  expect(screen.getAllByText("00.25.26.80.88").length).toBeGreaterThan(0);
});

it("offers no identity attachment, reclassification or exclusion on an automatic row of a names review", async () => {
  const { draft, replacement } = phoneDraft();
  render(<ReviewWorkspace {...props} draft={{ ...draft, identifierReviews: [] }}
    onPrepare={vi.fn(async () => ({ prepared: { stamp: "s", replacements: [replacement] } })) as never} />);
  const region = screen.getByRole("region", { name: "Carte des identités" });
  const row = await waitFor(() => {
    const found = region.querySelector<HTMLButtonElement>("button.identity-map-mention");
    expect(found).toBeTruthy();
    return found!;
  });
  // The row is not a selection target: nothing can be attached, merged or moved.
  expect(row.getAttribute("aria-pressed")).toBeNull();
  fireEvent.click(row);
  for (const label of [/Associer à une identité existante/, /Créer une nouvelle identité/, /Modifier la catégorie/, /Écarter/, /Exclure/, /Fusionner/]) {
    expect(screen.queryByRole("button", { name: label })).toBeNull();
    expect(screen.queryByRole("combobox", { name: label })).toBeNull();
  }
});

it("always explains a refused preparation and offers to undo the last action", async () => {
  const { draft } = phoneDraft();
  for (const [code, text] of [
    ["unmasked_critical", "Une donnée sensible ne peut pas rester en clair. Annulez la dernière action."],
    ["a_code_nobody_translated", "Cette combinaison de réponses n’a pas pu être vérifiée."],
  ] as const) {
    const onPrepare = vi.fn(async (edits: { decisions?: { action: string }[] }): Promise<never> => {
      throw edits.decisions?.every(item => item.action === "automatic") ? "review_required" : code;
    });
    render(<ReviewWorkspace {...props} draft={{ ...draft, identifierReviews: draft.identifierReviews.slice(0, 1) }}
      onPrepare={onPrepare as never} />);
    fireEvent.click(screen.getByRole("button", { name: "Décisions (1)" }));
    const card = document.getElementById("review-inline-decision")!;
    fireEvent.click(within(card).getAllByRole("button").find(button => /Conserver en clair/.test(button.textContent ?? ""))!);
    const alert = await screen.findByText(new RegExp(text));
    expect(alert.textContent).not.toMatch(/fiables\.\s*$/);
    fireEvent.click(screen.getByRole("button", { name: "Annuler la dernière action" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Décisions (1)" })).toBeTruthy());
    cleanup();
  }
});

/** Two questions of one category, with the native "leave in clear" flags given. */
function groupDraft(flags: boolean[]) {
  const { draft, questions } = phoneDraft();
  return { ...draft, identifierReviews: questions.map((question, i) => ({ ...question, canKeepInClear: flags[i] })) };
}
const preparing = () => vi.fn(async (_edits: { decisions?: { action: string }[] }) => ({ prepared: { stamp: "s", replacements: [] } }));
const card = () => within(document.getElementById("review-inline-decision")!);

it("offers to leave in clear only the questions that accept it", () => {
  for (const flag of [false, true]) {
    render(<ReviewWorkspace {...props} draft={groupDraft([flag, flag])} onPrepare={preparing() as never} />);
    fireEvent.click(screen.getByRole("button", { name: "Décisions (2)" }));
    expect(card().queryByRole("button", { name: /Conserver en clair/ }) !== null).toBe(flag);
    expect(screen.queryByRole("button", { name: "Laisser en clair toutes (2)" }) !== null).toBe(flag);
    cleanup();
  }
});

it("leaves in clear only the accepting questions of a mixed category and says what remains", async () => {
  const onPrepare = preparing();
  render(<ReviewWorkspace {...props} draft={groupDraft([false, true])} onPrepare={onPrepare as never} />);
  fireEvent.click(screen.getByRole("button", { name: "Laisser en clair toutes (1)" }));
  fireEvent.click(screen.getByRole("button", { name: "Confirmer (1)" }));
  expect(screen.getByText("1 appliquée, 1 à traiter une par une.")).toBeTruthy();
  await waitFor(() => expect(onPrepare.mock.lastCall?.[0].decisions).toEqual([{ action: "automatic" }, { action: "keep" }]));
});

it("undoes a grouped action with a single click", () => {
  for (const name of [/^Appliquer la proposition à toutes/, /^Laisser en clair toutes/]) {
    render(<ReviewWorkspace {...props} draft={groupDraft([true, true])} onPrepare={preparing() as never} />);
    fireEvent.click(screen.getByRole("button", { name }));
    fireEvent.click(screen.getByRole("button", { name: "Confirmer (2)" }));
    expect(screen.queryByRole("button", { name: "Décisions (2)" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Annuler l’action" }));
    expect(screen.getByRole("button", { name: "Décisions (2)" })).toBeTruthy();
    cleanup();
  }
});

it("puts the two numeric counters before the names to confirm", async () => {
  render(<ReviewWorkspace {...props} draft={{ ...groupDraft([true, true]), names: map }} onPrepare={preparing() as never} />);
  const counts = () => Array.from(document.querySelector(".review-counts")!.children, node => node.textContent!);
  const numbers = () => counts().slice(0, 2).map(value => Number.parseInt(value, 10));
  const names = counts()[2];
  expect(names).toMatch(/^Noms à confirmer : [1-9]/);
  const [active, remaining] = numbers();
  expect(Number.isInteger(active)).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Décisions (2)" }));
  fireEvent.click(card().getByRole("button", { name: "Remplacer cette valeur" }));
  await waitFor(() => expect(numbers()[1]).toBe(remaining - 1));
  expect(Number.isInteger(numbers()[0])).toBe(true);
  expect(counts()[2]).toBe(names);
});

it("offers on a candidate only what the native flags declare", () => {
  const onDecide = show(vi.fn(), { names: { ...map, candidates: [
    { key: "brumelle", surface: "Brumelle", reason: "model_person_not_admitted", occurrences: spans(2), attach: false, add: { start: 10, end: 15 } },
    { key: "preneur", surface: "preneur", reason: "model_person_not_admitted", occurrences: spans(1), attach: false },
  ] } });
  const [brumelle, preneur] = screen.getAllByRole("listitem");
  expect(within(brumelle).queryByRole("combobox")).toBeNull();
  expect(within(preneur).queryByRole("button", { name: "C’est une personne" })).toBeNull();
  // A place or an organization is declared on the written word itself.
  expect(within(preneur).getByRole("button", { name: "C’est un lieu" })).toBeTruthy();
  expect(within(preneur).queryByRole("combobox")).toBeNull();
  fireEvent.click(within(brumelle).getByRole("button", { name: "C’est une personne" }));
  expect(onDecide).toHaveBeenCalledExactlyOnceWith([{ action: "add_name", start: 10, end: 15 }]);
});

it("offers no per-name decision on a name the user added, and never attaches to it", () => {
  const added = { ...map.names[0], key: "brumelle", original: "Brumelle", added: true };
  show(vi.fn(), { names: { ...map, names: [map.names[1], added] } });
  expect(within(screen.getAllByRole("row")[2]).queryByRole("button")).toBeNull();
  for (const option of screen.getAllByRole("option")) expect(option.textContent).not.toBe("Brumelle");
});

it("replaces an earlier decision on the same name instead of stacking a second one", () => {
  const onDecide = show(vi.fn(), { actions: [
    { action: "is_name", key: "rose" }, { action: "attach", variant: "solvare", base: "armand" }] });
  fireEvent.click(within(screen.getAllByRole("row")[4]).getByRole("button", { name: "Pas un nom" }));
  expect(onDecide).toHaveBeenLastCalledWith([
    { action: "attach", variant: "solvare", base: "armand" }, { action: "not_a_name", key: "rose" }]);
  // Rejecting a base also drops the attachments the user made to it.
  fireEvent.click(within(screen.getAllByRole("row")[1]).getByRole("button", { name: "Pas un nom" }));
  expect(onDecide).toHaveBeenLastCalledWith([{ action: "is_name", key: "rose" }, { action: "not_a_name", key: "armand" }]);
});

it("shows the error code of a refused preparation, never anything from the document", async () => {
  for (const [rejection, code] of [["integrity", "integrity"], [{ nemo_failure: { stage: "x" } }, "nemo_failure"],
    [new Error("Zorvakel 09.12.34.56.78"), "unknown"]] as const) {
    const { draft } = phoneDraft();
    const onPrepare = vi.fn(async (): Promise<never> => { throw rejection; });
    render(<ReviewWorkspace {...props} draft={{ ...draft, identifierReviews: [] }} onPrepare={onPrepare} />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain(`(code : ${code})`);
    expect(alert.textContent).not.toContain("Zorvakel");
    cleanup();
  }
});

it("says an automatic row waits for the remaining answers, without any alert", async () => {
  const { draft } = phoneDraft();
  const onPrepare = vi.fn(async (): Promise<never> => { throw "identifier_review_required"; });
  render(<ReviewWorkspace {...props} draft={draft} onPrepare={onPrepare} />);
  await waitFor(() => expect(onPrepare).toHaveBeenCalled());
  await new Promise(resolve => setTimeout(resolve, 300));
  expect(screen.getAllByText("Remplacement calculé après les 2 réponses restantes").length).toBeGreaterThan(0);
  expect(screen.queryByText(/Aucune substitution disponible/)).toBeNull();
  expect(screen.queryByText(/choisissez une action/)).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("points a row to the alert when the preparation fails, instead of asking for an action", async () => {
  const { draft } = phoneDraft();
  const onPrepare = vi.fn(async (): Promise<never> => { throw "integrity"; });
  render(<ReviewWorkspace {...props} draft={{ ...draft, identifierReviews: [] }} onPrepare={onPrepare} />);
  await screen.findByRole("alert");
  expect(screen.getAllByText("Préparation refusée : voir l’alerte.").length).toBeGreaterThan(0);
  expect(screen.queryByText(/choisissez une action/)).toBeNull();
});
