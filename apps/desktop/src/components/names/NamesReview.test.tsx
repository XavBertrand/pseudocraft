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

it("answers a question from the document and from its card, and offers only what is possible", async () => {
  show();
  // A name question: it can be hidden or left, nothing else today.
  expect(card("Zorvane").queryByRole("button", { name: "C’est autre chose" })).toBeNull();
  await click(card("Solvaret").getByRole("button", { name: "C’est autre chose" }));
  expect(card("Solvaret").getByRole("button", { name: "C’est un lieu" })).toBeTruthy();
  const mark = [...document.querySelectorAll<HTMLElement>("[data-from]")].find(element => element.textContent === "Solvaret")!;
  await click(mark);
  const bubble = within(screen.getByRole("dialog", { name: "Que faire de ce passage ?" }));
  await click(bubble.getByRole("button", { name: "Laisser" }));
  expect(screen.queryByRole("dialog", { name: "Que faire de ce passage ?" })).toBeNull();
  expect(card2("Solvaret").getByRole("button", { name: /Solvaret visible/ })).toBeTruthy();
  await click(button("Changer : Solvaret"));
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
  expect(bubble.getByRole("button", { name: "C’est un lieu" })).toBeTruthy();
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
