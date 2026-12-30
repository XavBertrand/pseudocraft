// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { candidate, draft, name, question, spans } from "../../review/fixtures";
import type { NameAction, NameDecisionResult, PreparedReview, ReviewDraft, ReviewEdits, ReviewPreparation } from "../../types/workspace";
import { NamesReview } from "./NamesReview";

afterEach(cleanup);
const noop = () => undefined;

Object.defineProperties(HTMLDialogElement.prototype, {
  showModal: { configurable: true, value(this: HTMLDialogElement) { this.setAttribute("open", ""); } },
  close: { configurable: true, value(this: HTMLDialogElement) { this.removeAttribute("open"); } },
});

// Invented names only.
const text = "Élise Zorvane écrit à Quillon.\r\nÉlise attend l’avis de Solvaret.";

/** What the native side returns for these name actions. */
function native(actions: NameAction[] = []): ReviewDraft {
  return draft(text, {
    names: [name(text, "Élise"), name(text, "Zorvane",
      { status: actions.some(action => action.action === "is_name") ? "auto" : "ask" })],
    candidates: [candidate(text, "Quillon")],
  }, { identifierReviews: [question(text, "Solvaret")], nameDecisions: actions });
}

const decide = () => vi.fn(async (actions: NameAction[], decisions: { action: string }[]): Promise<NameDecisionResult> =>
  ({ review: native(actions), decisions: decisions as NameDecisionResult["decisions"], droppedDecisions: 0 }));

const replaced = (values: [string, string][]): PreparedReview["replacements"] => values
  .flatMap(([value, replacement]) => spans(text, value).map(span => ({ ...span, category: "person" as const, replacement })))
  .sort((a, b) => a.start - b.start);
const prepared: PreparedReview = { stamp: "s".repeat(64),
  replacements: replaced([["Élise", "Nora"], ["Zorvane", "Belcour"], ["Solvaret", "Marbier"]]) };
const prepare = () => vi.fn(async (_edits: ReviewEdits): Promise<ReviewPreparation> => ({ prepared }));

function show(over: Partial<Parameters<typeof NamesReview>[0]> = {}) {
  const props: Parameters<typeof NamesReview>[0] = {
    draft: native(), approved: null, busy: false, exporting: false, exportCancelled: false, error: null, conflict: null,
    language: "fr", onClose: noop, onBack: noop, onExport: noop, onResolveIssue: noop, onApprove: vi.fn(),
    onDecideNames: decide(), onPrepare: prepare(), ...over,
  };
  const view = render(<NamesReview {...props} />);
  return { props, ...view, update: (next: Partial<typeof props>) => view.rerender(<NamesReview {...props} {...next} />) };
}
const button = (label: string | RegExp) => screen.getByRole("button", { name: label });
const card = (word: string) => within(screen.getByRole("listitem", { name: new RegExp(`« ${word} »`) }));
const head = () => within(document.querySelector<HTMLElement>(".names-head")!);
const documentText = () => document.querySelector(".names-text")!.textContent;
const click = (element: Element) => act(async () => { fireEvent.click(element); });

async function answerAll() {
  await click(button("Tout cacher (2)"));
  await waitFor(() => expect(button("Enregistrer la copie").getAttribute("aria-disabled")).toBe("false"));
}

it("shows a provisional copy which cannot be saved while questions are open", async () => {
  const onPrepare = prepare();
  show({ onPrepare });
  expect(screen.getByText("Encore 2 questions avant d’enregistrer")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Enregistrer la copie" })).toBeNull();
  await click(button("Copie anonymisée"));
  expect(screen.getByText("Copie provisoire : il reste 2 questions.")).toBeTruthy();
  expect(documentText()).toContain("Faux-Élise Zorvane écrit");
  expect(fireEvent.copy(document.querySelector(".names-text")!)).toBe(false);
  await new Promise(resolve => setTimeout(resolve, 150));
  expect(onPrepare).not.toHaveBeenCalled();
});

it("hides every open question in one call and one step, then shows the exact copy", async () => {
  const onDecideNames = decide(), onPrepare = prepare(), onApprove = vi.fn();
  show({ onDecideNames, onPrepare, onApprove });
  await answerAll();
  expect(onDecideNames).toHaveBeenCalledOnce();
  expect(onDecideNames.mock.calls[0]![0]).toEqual([{ action: "is_name", key: "zorvane" }]);
  expect(onPrepare).toHaveBeenLastCalledWith({ excluded: [], added: [], decisions: [{ action: "separate" }],
    nameDecisions: [{ action: "is_name", key: "zorvane" }] });
  await click(button("Copie anonymisée"));
  expect(documentText()).toBe("Nora Belcour écrit à Quillon.\r\nNora attend l’avis de Marbier.");
  expect(screen.queryByText(/Copie provisoire/)).toBeNull();
  await click(button("Enregistrer la copie"));
  expect(onApprove).toHaveBeenCalledWith(onPrepare.mock.lastCall![0], true, prepared.stamp);
  // One step: a single undo reopens both questions.
  await click(head().getByRole("button", { name: "Annuler" }));
  await waitFor(() => expect(screen.getByText("Encore 2 questions avant d’enregistrer")).toBeTruthy());
  await click(button("Rétablir"));
  await waitFor(() => expect(screen.getByText("Vous avez répondu à tout.")).toBeTruthy());
});

it("saves with the stamp of the refreshed preparation when the native side returns one", async () => {
  const fresh = { ...prepared, stamp: "f".repeat(64) };
  const onApprove = vi.fn(async (): Promise<PreparedReview | undefined> => fresh);
  show({ onApprove });
  await answerAll();
  await click(button("Enregistrer la copie"));
  await click(button("Enregistrer la copie"));
  expect(onApprove).toHaveBeenLastCalledWith(expect.anything(), true, fresh.stamp);
});

it("refuses to save on a conflict, on a preparation error and on ranges which do not fit", async () => {
  for (const onPrepare of [
    vi.fn(async (): Promise<ReviewPreparation> => ({ conflict: spans(text, "Solvaret")[0]!, issue: "identity" })),
    vi.fn(async (): Promise<ReviewPreparation> => { throw "integrity"; }),
    vi.fn(async (): Promise<ReviewPreparation> => ({ prepared: { ...prepared,
      replacements: [{ start: 1, end: 3, category: "person", replacement: "X" }] } })),
  ]) {
    const onApprove = vi.fn();
    show({ onPrepare, onApprove });
    await click(button("Tout cacher (2)"));
    await screen.findByRole("alert", undefined, { timeout: 2000 });
    expect(button("Enregistrer la copie").getAttribute("aria-disabled")).toBe("true");
    await click(button("Enregistrer la copie"));
    expect(onApprove).not.toHaveBeenCalled();
    cleanup();
  }
});

it("keeps everything when the native side refuses a choice", async () => {
  const onDecideNames = vi.fn(async (): Promise<NameDecisionResult> => { throw "busy"; });
  show({ onDecideNames });
  await click(card("Zorvane").getByRole("button", { name: "Cacher" }));
  expect(screen.getByRole("alert").textContent).toMatch(/.+/);
  expect(screen.getByText("Encore 2 questions avant d’enregistrer")).toBeTruthy();
  expect(head().getByRole("button", { name: "Annuler" }).getAttribute("aria-disabled")).toBe("true");
});

it("sends one native call at a time and drops a reply about a review no longer shown", async () => {
  let reply!: (result: NameDecisionResult) => void;
  const onDecideNames = vi.fn(() => new Promise<NameDecisionResult>(resolve => { reply = resolve; }));
  const view = show({ onDecideNames });
  await click(card("Zorvane").getByRole("button", { name: "Cacher" }));
  await click(card("Zorvane").getByRole("button", { name: "Laisser" }));
  await click(button("Tout cacher (2)"));
  expect(onDecideNames).toHaveBeenCalledOnce();
  expect(screen.getByText("Application de votre choix…")).toBeTruthy();
  view.unmount();
  await act(async () => { reply({ review: native(), decisions: [], droppedDecisions: 0 }); });
  expect(view.props.onPrepare).not.toHaveBeenCalled();
});

const ten = ["Personne", "Lieu", "Organisme", "Adresse", "Date", "Téléphone", "E-mail", "Référence",
  "Numéro officiel ou bancaire", "Autre"];
const categoriesIn = (where: ReturnType<typeof within>) =>
  within(where.getByRole("group", { name: "Catégorie" })).getAllByRole("button").map(item => item.textContent);

it("answers a question from its card and from the document, every category a click away", async () => {
  show();
  // A question stays simple: hide, leave, and the categories folded.
  expect(card("Solvaret").queryByRole("group", { name: "Catégorie" })).toBeNull();
  await click(card("Solvaret").getByRole("button", { name: "Changer la catégorie" }));
  expect(categoriesIn(card("Solvaret"))).toEqual(ten);
  const mark = [...document.querySelectorAll<HTMLElement>("[data-from]")].find(element => element.textContent === "Solvaret")!;
  await click(mark);
  const bubble = within(screen.getByRole("dialog", { name: "Que faire de ce passage ?" }));
  expect(categoriesIn(bubble)).toEqual(ten);
  await click(bubble.getByRole("button", { name: "Laisser visible" }));
  expect(screen.queryByRole("dialog", { name: "Que faire de ce passage ?" })).toBeNull();
  expect(card2("Solvaret").getByRole("button", { name: /Solvaret visible/ })).toBeTruthy();
  // An answered card opens the same menu.
  await click(button("Modifier : Solvaret"));
  const again = within(screen.getByRole("dialog"));
  expect(again.getByRole("button", { name: "Laisser visible" }).getAttribute("aria-pressed")).toBe("true");
  await click(again.getByRole("button", { name: "Annuler mon choix" }));
  expect(card("Solvaret").getByRole("button", { name: "Cacher" })).toBeTruthy();
});
const card2 = (word: string) => within(document.querySelector<HTMLElement>(`[data-word="${word}"]`)!);

it("keeps the word of the text and the tabs in step, both ways", async () => {
  show();
  await click(screen.getByRole("tab", { name: /Visibles/ }));
  await click(document.querySelector('.names-chip')!);
  expect(document.querySelector("[data-here]")!.textContent).toBe("Quillon");
  const bubble = within(screen.getByRole("dialog"));
  expect(bubble.getByText(/reste visible/)).toBeTruthy();
  expect(categoriesIn(bubble)).toEqual(ten);
  await click(bubble.getByRole("button", { name: "Fermer" }));
  // From the text to the tab of the word.
  const elise = [...document.querySelectorAll<HTMLElement>("[data-from]")].find(element => element.textContent === "Élise")!;
  await click(elise);
  expect(screen.getByRole("tab", { name: /Cachés/ }).getAttribute("aria-selected")).toBe("true");
  expect(within(screen.getByRole("dialog")).getByText("1 sur 2")).toBeTruthy();
  await click(within(screen.getByRole("dialog")).getByRole("button", { name: "Suivant" }));
  expect(within(screen.getByRole("dialog")).getByText("2 sur 2")).toBeTruthy();
  expect(document.querySelector("[data-here]")!.getAttribute("data-from")).toBe(String(text.lastIndexOf("Élise")));
});

it("undoes and redoes with the keyboard, but never from a field", async () => {
  const onDecideNames = decide();
  show({ onDecideNames });
  await click(card("Zorvane").getByRole("button", { name: "Cacher" }));
  await click(screen.getByRole("tab", { name: /Cachés/ }));
  const search = screen.getByRole("searchbox", { name: "Chercher un nom" });
  await act(async () => { fireEvent.keyDown(search, { key: "z", ctrlKey: true }); });
  expect(onDecideNames).toHaveBeenCalledOnce();
  await act(async () => { fireEvent.keyDown(document.body, { key: "z", ctrlKey: true }); });
  expect(onDecideNames).toHaveBeenCalledTimes(2);
  expect(onDecideNames.mock.lastCall![0]).toEqual([]);
  await act(async () => { fireEvent.keyDown(document.body, { key: "y", ctrlKey: true }); });
  expect(onDecideNames).toHaveBeenCalledTimes(3);
});

it("reaches the words with one tab stop, arrows and Enter", async () => {
  show();
  const marks = [...document.querySelectorAll<HTMLElement>("[data-from]")];
  expect(marks.filter(element => element.tabIndex === 0)).toEqual([marks[0]]);
  marks[0]!.focus();
  fireEvent.keyDown(marks[0]!, { key: "ArrowRight" });
  expect(document.activeElement).toBe(marks[1]);
  expect(marks.filter(element => element.tabIndex === 0)).toEqual([marks[1]]);
  await act(async () => { fireEvent.keyDown(marks[1]!, { key: "Enter" }); });
  const bubble = screen.getByRole("dialog");
  expect(bubble.contains(document.activeElement)).toBe(true);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(marks[1]);
});

it("changes nothing once the copy is approved, and can go back or save", async () => {
  const onExport = vi.fn(), onBack = vi.fn();
  show({ approved: { token: "t", filename: "note_anonymise.txt", substitutions: 4, text: "" }, exportCancelled: true,
    onExport, onBack });
  expect(screen.queryByRole("button", { name: "Cacher" })).toBeNull();
  await click(button("Enregistrer la copie"));
  await click(button("Revenir à la vérification"));
  expect(onExport).toHaveBeenCalledOnce();
  expect(onBack).toHaveBeenCalledOnce();
});

it("refuses to save a copy which would leave a hidden word readable, and leads to it", async () => {
  const onApprove = vi.fn();
  show({ onApprove, onPrepare: vi.fn(async (): Promise<ReviewPreparation> => ({ prepared: { stamp: prepared.stamp,
    replacements: replaced([["Élise", "Nora"], ["Solvaret", "Marbier"]]) } })) });
  await click(button("Tout cacher (2)"));
  const alert = await screen.findByRole("alert", undefined, { timeout: 2000 });
  expect(alert.textContent).toContain("« Zorvane » doit être caché");
  expect(screen.queryByText(/n’a pas pu être préparée/)).toBeNull();
  expect(button("Enregistrer la copie").getAttribute("aria-disabled")).toBe("true");
  await click(button("Enregistrer la copie"));
  expect(onApprove).not.toHaveBeenCalled();
  await click(button("Copie anonymisée"));
  expect(screen.getByText("Copie provisoire.")).toBeTruthy();
  await click(within(alert).getByRole("button", { name: "Voir le passage" }));
  expect(document.querySelector("[data-here]")!.getAttribute("data-from")).toBe(String(text.indexOf("Zorvane")));
  expect(within(screen.getByRole("dialog")).getByRole("button", { name: "Laisser visible" })).toBeTruthy();
});

it("speaks of a selection only when a passage was selected", async () => {
  // Preparing the copy: nothing was selected, so nothing is said of it.
  show({ onPrepare: vi.fn().mockRejectedValue("invalid_review") });
  await click(button("Tout cacher (2)"));
  const alert = await screen.findByRole("alert", undefined, { timeout: 2000 });
  expect(alert.textContent).toBe("La copie exacte n’a pas pu être préparée.Réessayer");
  cleanup();
  show({ draft: corrected(), onDecideNames: vi.fn().mockRejectedValue("invalid_review"),
    onPreviewPassage: passages(), onPrepare: undefined });
  const at = long.indexOf("orte bl");
  await act(async () => select(at, at + "orte bl".length));
  const bubble = () => within(screen.getByRole("dialog", { name: "Cacher ce passage" }));
  await waitFor(() => expect(bubble().getByText("Cacher « porte bleue » ?")).toBeTruthy());
  await click(bubble().getByRole("button", { name: "Autre" }));
  expect((await screen.findByRole("alert")).textContent).toContain("Sélectionnez des passages complets");
});

it("abandons at once when nothing was chosen", async () => {
  const onClose = vi.fn();
  show({ onClose });
  await click(button("Abandonner la vérification"));
  expect(onClose).toHaveBeenCalledOnce();
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("asks before abandoning after a choice, even one undone since", async () => {
  const onClose = vi.fn();
  show({ onClose });
  await click(card("Zorvane").getByRole("button", { name: "Cacher" }));
  await click(head().getByRole("button", { name: "Annuler" }));
  button("Abandonner la vérification").focus();
  await click(button("Abandonner la vérification"));
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog", { name: "Abandonner la vérification ?" })).toBeTruthy();
  expect(document.activeElement).toBe(button("Continuer la vérification"));
  await click(button("Continuer la vérification"));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(button("Abandonner la vérification"));
  expect(onClose).not.toHaveBeenCalled();
  await click(button("Abandonner la vérification"));
  await click(button("Abandonner"));
  expect(onClose).toHaveBeenCalledOnce();
});

it("asks before abandoning a resumed review which already holds choices", async () => {
  const onClose = vi.fn();
  show({ onClose, draft: native([{ action: "is_name", key: "zorvane" }]) });
  await click(button("Abandonner la vérification"));
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog")).toBeTruthy();
});

it("does not count a choice the native side refused", async () => {
  const onClose = vi.fn();
  show({ onClose, onDecideNames: vi.fn(async (): Promise<NameDecisionResult> => { throw "busy"; }) });
  await click(card("Zorvane").getByRole("button", { name: "Cacher" }));
  await click(button("Abandonner la vérification"));
  expect(onClose).toHaveBeenCalledOnce();
});

it("keeps the switch, the legend and the banners out of the frame which scrolls", async () => {
  show();
  await click(button("Copie anonymisée"));
  const frame = document.querySelector(".names-text")!;
  for (const part of [button("Original"), screen.getByText("Oubli possible"), screen.getByText(/Copie provisoire/)])
    expect(frame.contains(part)).toBe(false);
  expect(frame.parentElement!.className).toBe("names-reading");
});

it("keeps the bubble on screen when its word is scrolled out of the frame", async () => {
  show();
  const mark = document.querySelector<HTMLElement>(".names-text [data-from]")!;
  mark.getBoundingClientRect = () => ({ top: -500, bottom: -480, left: 100, right: 160 } as DOMRect);
  await click(mark);
  expect(screen.getByRole("dialog").style.top).toBe("12px");
});

// Accents, an emoji before the passage and Windows line endings.
const long = "📎 Élise écrit à Brumanges.\r\nLa porte bleue 🌙 reste close.\r\nUne autre porte bleue aussi.";
const bytes = (value: string) => new TextEncoder().encode(value).length;
const byteSpan = (value: string, nth = 0) => {
  let at = long.indexOf(value);
  for (let i = 0; i < nth; i++) at = long.indexOf(value, at + 1);
  const start = bytes(long.slice(0, at));
  return { start, end: start + bytes(value) };
};
function corrected(actions: NameAction[] = []): ReviewDraft {
  const hidden = actions.flatMap(action => action.action === "hide_passage" ? [action] : []);
  const place = actions.some(action => action.action === "recategorize");
  return draft(long, {
    names: place ? [] : [name(long, "Élise", { corrections: ["place", "organization"] })],
    replaced: [
      ...(place ? [{ kind: "place" as const, original: "Élise", replacement: "Lieu A", canKeep: false,
        occurrences: [byteSpan("Élise")] }] : []),
      ...(hidden.length ? [{ kind: "masked" as const, original: "porte bleue", replacement: "", canKeep: false,
        occurrences: [byteSpan("porte bleue"), byteSpan("porte bleue", 1)] }] : []),
    ],
  }, { nameDecisions: actions });
}
const correct = () => vi.fn(async (actions: NameAction[]): Promise<NameDecisionResult> =>
  ({ review: corrected(actions), decisions: [], droppedDecisions: 0 }));
const passages = () => vi.fn(async (_actions: NameAction[], _start: number, _end: number) =>
  [byteSpan("porte bleue"), byteSpan("porte bleue", 1)]);
const mark = (written: string) => [...document.querySelectorAll<HTMLElement>(".names-text [data-from]")]
  .find(element => element.textContent === written)!;

function select(from: number, to: number) {
  const root = document.querySelector<HTMLElement>(".names-text")!;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  let at = 0;
  for (let node = walker.nextNode() as Text | null, started = false; node; node = walker.nextNode() as Text | null) {
    const end = at + node.length;
    if (!started && from < end) { range.setStart(node, from - at); started = true; }
    if (started && to <= end) { range.setEnd(node, to - at); break; }
    at = end;
  }
  window.getSelection()!.removeAllRanges();
  window.getSelection()!.addRange(range);
  fireEvent.mouseUp(root);
}

it("changes what a word is from its bubble, to any category, and takes it back", async () => {
  const onDecideNames = correct();
  show({ draft: corrected(), onDecideNames });
  await click(mark("Élise"));
  const bubble = () => within(screen.getByRole("dialog", { name: "Que faire de ce passage ?" }));
  expect(categoriesIn(bubble())).toEqual(ten);
  expect(bubble().getByRole("button", { name: "Personne" }).getAttribute("aria-pressed")).toBe("true");
  await click(bubble().getByRole("button", { name: "Personne" }));
  expect(onDecideNames).not.toHaveBeenCalled();
  await click(bubble().getByRole("button", { name: "Lieu" }));
  expect(onDecideNames).toHaveBeenLastCalledWith(
    [{ action: "hide_as", ...byteSpan("Élise"), category: "place" }], expect.anything());
  expect(screen.getByText("« Élise » : lieu, caché partout.")).toBeTruthy();
  await click(mark("Élise"));
  await click(bubble().getByRole("button", { name: "Annuler mon choix" }));
  expect(onDecideNames).toHaveBeenLastCalledWith([], expect.anything());
});

it("shows what a selection will really hide before hiding it, in native byte positions", async () => {
  const onDecideNames = correct(), onPreviewPassage = passages();
  show({ draft: corrected(), onDecideNames, onPreviewPassage });
  const at = long.indexOf("orte bl");
  await act(async () => select(at, at + "orte bl".length));
  const bubble = () => within(screen.getByRole("dialog", { name: "Cacher ce passage" }));
  await waitFor(() => expect(bubble().getByText("Cacher « porte bleue » ?")).toBeTruthy());
  expect(onPreviewPassage).toHaveBeenLastCalledWith([], byteSpan("orte bl").start, byteSpan("orte bl").end);
  expect(bubble().getByText("La sélection s’étend aux mots entiers et à ce qu’ils touchent.")).toBeTruthy();
  expect(bubble().getByText(/Caché à 2 endroits\..*majuscules/)).toBeTruthy();
  expect(onDecideNames).not.toHaveBeenCalled();
  const offered = within(bubble().getByRole("group", { name: "Cacher comme" })).getAllByRole("button");
  expect(offered.map(button => button.textContent)).toEqual(["Personne", "Lieu", "Organisme", "Autre", "Plus de choix"]);
  await click(bubble().getByRole("button", { name: "Autre" }));
  expect(onDecideNames).toHaveBeenLastCalledWith(
    [{ action: "hide_passage", ...byteSpan("porte bleue") }], expect.anything());
  expect(screen.getByText("« porte bleue » est caché partout.")).toBeTruthy();
  await click(head().getByRole("button", { name: "Annuler" }));
  expect(onDecideNames).toHaveBeenLastCalledWith([], expect.anything());
  await click(head().getByRole("button", { name: "Rétablir" }));
  expect(onDecideNames).toHaveBeenLastCalledWith(
    [{ action: "hide_passage", ...byteSpan("porte bleue") }], expect.anything());
});

it("hides a selected passage as what the user says it is", async () => {
  const onDecideNames = correct();
  show({ draft: corrected(), onDecideNames, onPreviewPassage: passages() });
  const at = long.indexOf("orte bl");
  await act(async () => select(at, at + "orte bl".length));
  const bubble = () => within(screen.getByRole("dialog", { name: "Cacher ce passage" }));
  await waitFor(() => expect(bubble().getByText("Cacher « porte bleue » ?")).toBeTruthy());
  await click(bubble().getByRole("button", { name: "Lieu" }));
  expect(onDecideNames).toHaveBeenLastCalledWith(
    [{ action: "hide_as", ...byteSpan("porte bleue"), category: "place" }], expect.anything());
});

it("shows one list of categories for a word which has none, and lengthens it on demand", async () => {
  const onDecideNames = correct();
  const unknown = () => draft(long, { candidates: [candidate(long, "Brumanges", { reason: "capitalized_unknown" })] });
  show({ draft: unknown(), onDecideNames });
  await click(mark("Brumanges"));
  const bubble = () => within(screen.getByRole("dialog", { name: "Que faire de ce passage ?" }));
  const listed = () => within(bubble().getByRole("group", { name: "Cacher comme" })).getAllByRole("button")
    .map(button => button.textContent);
  expect(listed()).toEqual(["Personne", "Lieu", "Organisme", "Autre", "Plus de choix"]);
  expect(bubble().queryByText("Catégorie")).toBeNull();
  expect(bubble().queryByRole("button", { name: "Adresse" })).toBeNull();
  await click(bubble().getByRole("button", { name: "Plus de choix" }));
  expect(listed()).toEqual(ten);
  expect(document.activeElement).toBe(bubble().getByRole("button", { name: "Adresse" }));
  await click(bubble().getByRole("button", { name: "Date" }));
  expect(onDecideNames).toHaveBeenLastCalledWith(
    [{ action: "recategorize", ...byteSpan("Brumanges"), category: "date" }], expect.anything());
});

it("gives a selected passage any category from the same list", async () => {
  const onDecideNames = correct();
  show({ draft: corrected(), onDecideNames, onPreviewPassage: passages() });
  const at = long.indexOf("orte bl");
  await act(async () => select(at, at + "orte bl".length));
  const bubble = () => within(screen.getByRole("dialog", { name: "Cacher ce passage" }));
  await waitFor(() => expect(bubble().getByText("Cacher « porte bleue » ?")).toBeTruthy());
  await click(bubble().getByRole("button", { name: "Plus de choix" }));
  await click(bubble().getByRole("button", { name: "Référence" }));
  expect(onDecideNames).toHaveBeenLastCalledWith(
    [{ action: "recategorize", ...byteSpan("porte bleue"), category: "reference" }], expect.anything());
});

it("shows the same single list on the card of a question about sensitive data", async () => {
  const asked = draft(long, {}, { identifierReviews: [{ ...question(long, "Brumanges"),
    category: "sensitive_data", reason: "identifier" }] });
  show({ draft: asked, onDecideNames: correct() });
  expect(card("Brumanges").queryByRole("button", { name: "Changer la catégorie" })).toBeNull();
  expect(card("Brumanges").queryByRole("button", { name: "Cacher" })).toBeNull();
  await click(card("Brumanges").getByRole("button", { name: "Plus de choix" }));
  expect(within(card("Brumanges").getByRole("group", { name: "Cacher comme" })).getAllByRole("button")
    .map(button => button.textContent)).toEqual(ten);
});

it("hides a passage typed with the keyboard and says when it is not written so", async () => {
  const onPreviewPassage = passages();
  show({ draft: corrected(), onPreviewPassage });
  await click(button("Cacher un passage"));
  const bubble = () => within(screen.getByRole("dialog", { name: "Cacher ce passage" }));
  const field = () => bubble().getByRole("textbox", { name: "Mots à cacher, tels qu’ils sont écrits" });
  fireEvent.change(field(), { target: { value: "Porte Bleue" } });
  await click(bubble().getByRole("button", { name: "Voir ce qui sera caché" }));
  expect(bubble().getByRole("alert").textContent).toBe("Ces mots ne sont pas écrits ainsi dans le document.");
  expect(onPreviewPassage).not.toHaveBeenCalled();
  fireEvent.change(field(), { target: { value: "  porte bleue " } });
  await click(bubble().getByRole("button", { name: "Voir ce qui sera caché" }));
  await waitFor(() => expect(bubble().getByText("Cacher « porte bleue » ?")).toBeTruthy());
  expect(onPreviewPassage).toHaveBeenLastCalledWith([], byteSpan("porte bleue").start, byteSpan("porte bleue").end);
});

it("leaves the review as it was when the native side refuses a passage or a correction", async () => {
  const onDecideNames = vi.fn().mockRejectedValue("invalid_review");
  const onPreviewPassage = vi.fn().mockRejectedValue("invalid_span");
  // No preparation: the fake one does not cover this draft, and its banner would
  // be a second alert once its delay elapsed, as on a slow machine.
  show({ draft: corrected(), onDecideNames, onPreviewPassage, onPrepare: undefined });
  const before = documentText();
  const at = long.indexOf("reste");
  await act(async () => select(at, at + 5));
  await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("Rien n’a changé."));
  expect(screen.queryByRole("button", { name: "Cacher ce passage" })).toBeNull();
  await click(within(screen.getByRole("dialog")).getByRole("button", { name: "Annuler" }));
  window.getSelection()!.removeAllRanges(); // a real click collapses it
  await click(mark("Élise"));
  await click(button("Lieu"));
  await waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
  expect(documentText()).toBe(before);
  expect(head().getByRole("button", { name: "Annuler" }).getAttribute("aria-disabled")).toBe("true");
});

it("marks the clicked card at once, while the native side computes", async () => {
  let finish!: (value: NameDecisionResult) => void;
  const onDecideNames = vi.fn((_actions: NameAction[]) => new Promise<NameDecisionResult>(resolve => { finish = resolve; }));
  show({ onDecideNames });
  const item = () => screen.getByRole("listitem", { name: /« Zorvane »/ });
  await click(card("Zorvane").getByRole("button", { name: "Cacher" }));
  expect(item().getAttribute("aria-busy")).toBe("true");
  const actions = onDecideNames.mock.calls[0]![0];
  await act(async () => finish({ review: native(actions), decisions: [{ action: "automatic" }], droppedDecisions: 0 }));
  expect(document.querySelector("[data-working]")).toBeNull();
});

it("says what the reading of a PDF leaves out before it is saved", () => {
  const notes = "[PAGE NON TRANSCRITE / PAGE NOT TRANSCRIBED]\n[PASSAGE ILLISIBLE NON TRANSCRIT]";
  show({ draft: { ...native(), format: "pdf", ocrReviewed: true, wrappedTablePages: [2],
    text: `${text}\n${notes}` } });
  const notice = screen.getByRole("note").textContent;
  expect(notice).toContain("La copie sera un fichier Markdown");
  expect(notice).toContain("2 zones ou pages n’ont pas été lues");
  expect(notice).toContain("tableau. Pages : 2");
  cleanup();
  show();
  expect(screen.queryByRole("note")).toBeNull();
});

it("counts apart the numbers to check against the PDF", () => {
  show({ draft: { ...native(), format: "pdf", ocrReviewed: true,
    text: `${text}\n469,50 [NOMBRE À VÉRIFIER]\n[UN NOMBRE DU PDF N'A PAS ÉTÉ LU ICI]` } });
  const notice = screen.getByRole("note").textContent;
  expect(notice).toContain("2 nombres à vérifier");
  expect(notice).not.toContain("n’ont pas été lues");
  expect(notice).not.toContain("n’a pas été lue");
});

// A phone number replaced by rule, invented.
const call = "Élise appelle le 06 11 22 33 44, puis le 06 11 22 33 44.";
const number = spans(call, "06 11 22 33 44");
/** The native side of a value which can be left, once confirmed. */
function phone(actions: NameAction[] = []): ReviewDraft {
  const left = actions.some(action => action.action === "leave_sensitive");
  return draft(call, { names: [name(call, "Élise")], ...(left && { confirmed: number.map(span => ({ ...span, by: [number[0]!.start] })) }) }, {
    nameDecisions: actions,
    entities: left ? [] : number.map((span, index) => ({ ...span, index, category: "phone_number" as const,
      source: "rule" as const, pseudonym: "07 00 00 00 00" })),
  });
}
const phoneCalls = () => ({
  draft: phone(), onPrepare: undefined,
  onDecideNames: vi.fn(async (actions: NameAction[]): Promise<NameDecisionResult> =>
    ({ review: phone(actions), decisions: [], droppedDecisions: 0 })),
  onPreviewLeft: vi.fn(async () => ({ left: number, hidden: [] })),
});

it("leaves a sensitive value only after showing what will be visible and how many times", async () => {
  const calls = phoneCalls();
  show(calls);
  await click(screen.getByRole("tab", { name: /Cachés/ }));
  await click(button("Modifier : 06 11 22 33 44"));
  const bubble = () => within(screen.getByRole("dialog", { name: "Que faire de ce passage ?" }));
  await click(bubble().getByRole("button", { name: "Laisser visible partout" }));
  const asked = () => within(screen.getByRole("dialog", { name: "Laisser cette donnée visible ?" }));
  expect(asked().getByText("Seront visibles dans la copie, à 2 endroits :")).toBeTruthy();
  expect(asked().getByRole("listitem").textContent).toBe("06 11 22 33 44 2 fois");
  // The keyboard starts on the protective answer, which changes nothing.
  expect(document.activeElement?.textContent).toBe("Garder cachée");
  await click(asked().getByRole("button", { name: "Garder cachée" }));
  expect(calls.onDecideNames).not.toHaveBeenCalled();

  await click(button("Modifier : 06 11 22 33 44"));
  await click(bubble().getByRole("button", { name: "Laisser visible partout" }));
  await click(asked().getByRole("button", { name: "Laisser visible" }));
  expect(calls.onDecideNames).toHaveBeenLastCalledWith(
    [{ action: "leave_sensitive", ...number[0]! }], expect.anything());

  // Always flagged, with a way back in one click.
  await click(screen.getByRole("tab", { name: /Visibles/ }));
  expect(screen.getByRole("heading", { name: "Données sensibles visibles" })).toBeTruthy();
  await click(button("Cacher à nouveau : 06 11 22 33 44"));
  expect(calls.onDecideNames).toHaveBeenLastCalledWith([], expect.anything());
});

it("offers no leaving of a sensitive value which cannot be shown first", async () => {
  show({ ...phoneCalls(), onPreviewLeft: undefined });
  await click(screen.getByRole("tab", { name: /Cachés/ }));
  await click(button("Modifier : 06 11 22 33 44"));
  expect(within(screen.getByRole("dialog")).queryByRole("button", { name: /Laisser visible/ })).toBeNull();
});

it("says why a chosen category gives a neutral label, and keeps it pressed", async () => {
  const span = number[0]!;
  show({ onPrepare: undefined, draft: draft(call, {
    replaced: [{ kind: "masked", original: "06 11 22 33 44", replacement: "DONNEE-PROTEGEE-1", occurrences: number, canKeep: false }],
    chosen: [{ span, category: "email" }],
  }) });
  await click(mark("06 11 22 33 44"));
  const bubble = within(screen.getByRole("dialog"));
  expect(bubble.getByText(/étiquette neutre/)).toBeTruthy();
  expect(bubble.getByRole("button", { name: "E-mail" }).getAttribute("aria-pressed")).toBe("true");
});
