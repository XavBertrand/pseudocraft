// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { candidate, draft, name, spans } from "../../review/fixtures";
import { textesMessage } from "../../lib/textesMessage";
import type { CaseBackend, CaseView, MessageAnswer, NameAction, PreparedMessage, ReviewEdits } from "../../types/workspace";
import { MessageWorkspace, newMessage } from "./MessageWorkspace";

afterEach(cleanup);
Object.defineProperties(HTMLDialogElement.prototype, {
  showModal: { configurable: true, value(this: HTMLDialogElement) { this.setAttribute("open", ""); } },
  close: { configurable: true, value(this: HTMLDialogElement) { this.removeAttribute("open"); } },
});

// Invented names only.
const view: CaseView = { selection: { caseId: "c", generation: 1 }, documents: [], mappingCount: 1,
  case: { id: "c", name: "Dossier inventé", activeRevision: "r", lastUsedAt: 0 } };
const QUESTION = "Que veut Zorvane de Quillon ?";
const texts = textesMessage.fr;

/** What the native side returns: "Zorvane" is known, "Quillon" was seen by the model. */
function native(text: string, actions: NameAction[] = [], over: Partial<PreparedMessage> = {}): PreparedMessage {
  const known = spans(text, "Zorvane"), seen = spans(text, "Quillon");
  const added = actions.some(action => action.action === "is_name" || action.action === "add_name");
  const token = `t${++count}`;
  return {
    questions: [], kept: [], suspects: seen.length && !added ? ["Quillon"] : [],
    review: { ...draft(text, {
      revision: `n${actions.length}`,
      names: [...(known.length ? [name(text, "Zorvane")] : []), ...(added ? [name(text, "Quillon")] : [])],
      candidates: seen.length && !added ? [candidate(text, "Quillon", { reason: "model_person_not_admitted" })] : [],
    }, { nameDecisions: actions }), token, selection: view.selection, revisionId: "r" },
    ...over,
  };
}
let count = 0;

function show(over: Partial<CaseBackend> = {}, shown = true) {
  let message = "";
  let actions: NameAction[] = [];
  const backend = {
    prepareMessage: vi.fn(async (_selection, text: string, _answers: MessageAnswer[]) => {
      message = text; actions = [];
      return native(text);
    }),
    copyMessage: vi.fn(async () => {}),
    cancel: vi.fn(async () => {}),
    decideNames: vi.fn(async (_s, _t, _r, next: NameAction[], decisions) => {
      actions = next;
      return { review: { ...native(message, next).review, token: _t }, decisions, droppedDecisions: 0 };
    }),
    prepareReview: vi.fn(async (_s, _t, _edits: ReviewEdits) => ({ prepared: { stamp: "s".repeat(64),
      replacements: [["Zorvane", "Belcour"], ...(actions.length ? [["Quillon", "Marbier"]] : [])]
        .flatMap(([real, fake]) => spans(message, real!).map(span => ({ ...span, category: "person" as const, replacement: fake! })))
        .sort((a, b) => a.start - b.start) } })),
    ...over,
  } as unknown as CaseBackend;
  const calls = { onInstall: vi.fn(), onRestore: vi.fn(), onCopied: vi.fn(), onUnsaved: vi.fn() };
  const memory = newMessage();
  const element = (visible: boolean) => <MessageWorkspace memory={memory} active={view} backend={backend} language="fr"
    shown={visible} disabled={false} onBusy={work => work()} {...calls} />;
  const result = render(element(shown));
  return { backend, memory, ...calls, visible: (visible: boolean) => result.rerender(element(visible)) };
}

const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: texts.input });
const type = (value: string) => act(async () => { fireEvent.change(field(), { target: { value } }); });
const button = (label: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name: label });
const click = (element: Element) => act(async () => { fireEvent.click(element); });
const prepare = async (value: string) => { await type(value); await click(button(texts.prepare)); };
const output = () => document.querySelector(".message-text")!.textContent;
const ready = () => waitFor(() => expect(button(texts.copy).disabled).toBe(false));
const card = () => within(screen.getByRole("listitem", { name: /Quillon/ }));

it("prepares from the keyboard and never copies before every question is answered", async () => {
  const { backend, onUnsaved } = show();
  await type(QUESTION);
  expect(onUnsaved).toHaveBeenLastCalledWith(true);
  await act(async () => { fireEvent.keyDown(field(), { key: "Enter", ctrlKey: true }); });
  expect(backend.prepareMessage).toHaveBeenCalledWith(view.selection, QUESTION, []);
  // A name the model saw is asked, never left readable in silence.
  expect(await screen.findByText(texts.questions(1))).toBeTruthy();
  expect(button(texts.copy).disabled).toBe(true);
  await click(card().getByRole("button", { name: "Cacher" }));
  await ready();
  expect(vi.mocked(backend.decideNames!).mock.lastCall![3]).toEqual([{ action: "is_name", key: "quillon" }]);
  expect(output()).toBe("Que veut Belcour de Marbier ?");
  // The real name is said with its replacement.
  expect(button(texts.insteadOf("Marbier", "Quillon"))).toBeTruthy();
});

it("copies what is shown with the sentence for the AI, then forgets the warning", async () => {
  const { backend, onUnsaved, onCopied, onRestore } = show();
  await prepare("Bonjour Zorvane");
  await ready();
  expect(screen.getByText(texts.header)).toBeTruthy();
  await click(button(texts.copy));
  expect(backend.copyMessage).toHaveBeenCalledWith(view.selection, expect.any(String), expect.anything(), [], "s".repeat(64), "fr");
  expect(onCopied).toHaveBeenCalledOnce();
  expect(onUnsaved).toHaveBeenLastCalledWith(false);
  await click(button(texts.restore));
  expect(onRestore).toHaveBeenCalledOnce();
});

it("removes and puts back the sentence for the AI", async () => {
  const { backend } = show();
  await prepare("Bonjour Zorvane");
  await ready();
  await click(button(texts.removeHeader));
  expect(screen.queryByText(texts.header)).toBeNull();
  await click(button(texts.copy));
  expect(vi.mocked(backend.copyMessage!).mock.lastCall![5]).toBeNull();
  await click(button(texts.addHeader));
  expect(screen.getByText(texts.header)).toBeTruthy();
});

it("says the copy is out of date as soon as the text changes", async () => {
  const { backend } = show();
  await prepare("Bonjour Zorvane");
  await ready();
  await type("Bonjour Zorvane !");
  expect(screen.getByText(texts.stale)).toBeTruthy();
  expect(button(texts.copy).disabled).toBe(true);
  expect(backend.copyMessage).not.toHaveBeenCalled();
});

it("keeps a word visible only on a choice, and sends that choice with the copy", async () => {
  const { backend } = show();
  await prepare(QUESTION);
  await click(card().getByRole("button", { name: "Laisser" }));
  await ready();
  expect(output()).toBe("Que veut Belcour de Quillon ?");
  await click(button(texts.copy));
  expect(vi.mocked(backend.copyMessage!).mock.lastCall![3]).toEqual(["Quillon"]);
});

it("asks about the typed text and prepares again with each answer", async () => {
  const asked = { id: "near:zorvan", kind: "near" as const, typed: "Zorvan", known: "Zorvane" };
  const prepareMessage = vi.fn(async (_s: unknown, text: string, answers: MessageAnswer[]) =>
    native(text, [], { questions: answers.length ? [] : [asked] }));
  show({ prepareMessage });
  await prepare("Vu Zorvan");
  expect(screen.getByText(texts.near("Zorvan", "Zorvane"))).toBeTruthy();
  expect(button(texts.copy).disabled).toBe(true);
  await click(button(texts.nearNo));
  expect(prepareMessage.mock.lastCall![2]).toEqual([{ id: asked.id, yes: false }]);
});

it("says when there is nothing to hide, and still copies", async () => {
  show();
  await prepare("Comment calculer un préavis ?");
  await ready();
  expect(screen.getByText(texts.nothing)).toBeTruthy();
});

it("prepares again, with the same text, when the case moved", async () => {
  const copyMessage = vi.fn().mockRejectedValueOnce("stale_revision").mockResolvedValue(undefined);
  const { backend } = show({ copyMessage });
  await prepare("Bonjour Zorvane");
  await ready();
  await click(button(texts.copy));
  await waitFor(() => expect(backend.prepareMessage).toHaveBeenCalledTimes(2));
  expect(field().value).toBe("Bonjour Zorvane");
  expect(await screen.findByText(texts.changed)).toBeTruthy();
});

it("says nothing was copied when the save is refused", async () => {
  const { onCopied } = show({ copyMessage: vi.fn().mockRejectedValue("integrity") });
  await prepare("Bonjour Zorvane");
  await ready();
  await click(button(texts.copy));
  expect(screen.getByRole("alert").textContent).toContain(texts.notCopied);
  expect(screen.queryByText(texts.copied)).toBeNull();
  expect(onCopied).not.toHaveBeenCalled();
});

it("offers the installation when the model is missing", async () => {
  const { onInstall } = show({ prepareMessage: vi.fn().mockRejectedValue("nemo_model_missing") });
  await prepare("Bonjour");
  expect(screen.getByRole("alert").textContent).toContain(texts.missing);
  await click(within(screen.getByRole("alert")).getByRole("button"));
  expect(onInstall).toHaveBeenCalledOnce();
});

it("keeps the text while another page is shown, and drops the native review", async () => {
  const { backend, visible } = show();
  await prepare("Bonjour Zorvane");
  await ready();
  visible(false);
  expect(backend.cancel).toHaveBeenCalledOnce();
  visible(true);
  expect(field().value).toBe("Bonjour Zorvane");
  expect(button(texts.prepare).disabled).toBe(false);
});

it("empties the screen on a new message", async () => {
  const { memory, onUnsaved } = show();
  await prepare("Bonjour Zorvane");
  await click(button(texts.again));
  expect(field().value).toBe("");
  expect(memory.input).toBe("");
  expect(onUnsaved).toHaveBeenLastCalledWith(false);
  expect(document.querySelector(".message-text")).toBeNull();
});

it("stops a preparation on demand, without reporting an error", async () => {
  let progress: (event: unknown) => void = () => {};
  let fail: (reason: unknown) => void = () => {};
  const cancelImport = vi.fn(async () => { fail("import_cancelled"); return true; });
  show({
    prepareMessage: vi.fn(() => new Promise<never>((_, reject) => { fail = reject; })),
    onImportProgress: vi.fn(async (handler: typeof progress) => { progress = handler; return () => {}; }),
    cancelImport,
  });
  await type("Bonjour Zorvane");
  await act(async () => { fireEvent.keyDown(field(), { key: "Enter", ctrlKey: true }); });
  await act(async () => { progress({ selection: view.selection, importId: 7, stage: "nemo" }); });
  await click(button(texts.cancel));
  expect(cancelImport).toHaveBeenCalledWith(view.selection, 7);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(field().value).toBe("Bonjour Zorvane");
  expect(button(texts.prepare).disabled).toBe(false);
});

it("asks about a file name as a whole, and keeps it only on request", async () => {
  const asked = { id: "file:zorvane.pdf", kind: "file" as const, typed: "zorvane.pdf", known: "Zorvane" };
  const prepareMessage = vi.fn(async (_s: unknown, text: string, answers: MessageAnswer[]) =>
    native(text, [], { questions: answers.length ? [] : [asked] }));
  show({ prepareMessage });
  await prepare("Lis zorvane.pdf");
  expect(screen.getByText(texts.file("zorvane.pdf", "Zorvane"))).toBeTruthy();
  expect(button(texts.copy).disabled).toBe(true);
  await click(button("Cacher"));
  expect(prepareMessage.mock.lastCall![2]).toEqual([{ id: asked.id, yes: true }]);
});

it("offers the categories of the names review for a word which has none", async () => {
  const prepareMessage = vi.fn(async (_s: unknown, text: string) => ({
    questions: [], kept: [], suspects: ["Quillon"],
    review: { ...draft(text, { revision: "n0", candidates: [candidate(text, "Quillon", { reason: "capitalized_unknown" })] }),
      token: "u", selection: view.selection, revisionId: "r" },
  }) as PreparedMessage);
  const decideNames = vi.fn(async (...args: Parameters<NonNullable<CaseBackend["decideNames"]>>) => new Promise<never>(() => void args));
  show({ prepareMessage, decideNames });
  await prepare("Que veut Quillon ?");
  const offered = within(card().getByRole("group", { name: "Cacher comme" }));
  expect(offered.getAllByRole("button").map(item => item.textContent))
    .toEqual(["Personne", "Lieu", "Organisme", "Autre", "Plus de choix"]);
  expect(card().queryByRole("button", { name: "Cacher" })).toBeNull();
  expect(card().getByRole("button", { name: "Laisser" })).toBeTruthy();
  await click(offered.getByRole("button", { name: "Organisme" }));
  // As in the review of a document: its own gesture where it has one.
  expect(decideNames.mock.lastCall![3]).toEqual([{ action: "declare_organization", ...spans("Que veut Quillon ?", "Quillon")[0] }]);
});
