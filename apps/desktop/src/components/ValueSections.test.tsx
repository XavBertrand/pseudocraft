// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { NameAction, NameDecisionResult, NameMap, ReviewDraft } from "../types/workspace";
import { ReviewWorkspace } from "./ReviewWorkspace";

afterEach(cleanup);
const noop = () => undefined;

// Invented values only.
const text = "Né le 2 avril 1970 à Belrive. Revu à Belrive le 9 juin 2021 par Zorvany. Lot 44. Lot 44.";
const at = (word: string, from = 0) => {
  const start = text.indexOf(word, from);
  const bytes = (to: number) => new TextEncoder().encode(text.slice(0, to)).length;
  return { start: bytes(start), end: bytes(start + word.length) };
};
const belrive = [at("Belrive"), at("Belrive", text.indexOf("Belrive") + 1)];
const map: NameMap = {
  revision: "r1", names: [],
  candidates: [{ key: "zorvany", surface: "Zorvany", reason: "model_person_not_admitted", occurrences: [at("Zorvany")] }],
  replaced: [
    { kind: "birth_date", original: "2 avril 1970", replacement: "17 mai 1970", occurrences: [at("2 avril 1970")], canKeep: true },
    { kind: "place", original: "Belrive", replacement: "Valmont", occurrences: belrive, canKeep: true },
  ],
  kept: [
    { original: "9 juin 2021", reason: "model_birth_label", occurrences: [at("9 juin 2021")], canReplace: true },
    { original: "44", reason: "public_number", occurrences: [at("44"), at("44", text.indexOf("44") + 1)], canReplace: true },
  ],
  questionGroups: [[0, 1]],
};
const questions = [at("Lot"), at("Lot", text.indexOf("Lot") + 1)]
  .map(span => ({ ...span, category: "location" as const, reason: "ambiguous_identity" as const, candidates: [] }));
const draft = (names: NameMap = map, over: Partial<ReviewDraft> = {}): ReviewDraft => ({
  token: "synthetic-token", filename: "synthetic.txt", text, entities: [], identifierReviews: questions, names,
  detectionEngine: "nemo", nemoProfile: "experimental_s2", nemoLlmEnabled: false, analysisRoute: "c11_names", ...over,
});
const props = {
  approved: null, filename: "synthetic.txt", busy: false, exporting: false, previewRequested: false, exportCancelled: false,
  error: null, conflict: null, language: "fr" as const, onLanguage: noop, onClose: noop, onApprove: noop, onBack: noop,
  onFilename: noop, onExport: noop, onResolveIssue: noop,
};
const reply = (names: NameMap, nameDecisions: NameAction[]): NameDecisionResult =>
  ({ review: draft(names, { nameDecisions }), decisions: [], droppedDecisions: 0 });
function show(shown: ReviewDraft = draft(), onDecideNames = vi.fn(async (actions: NameAction[]) => reply(map, actions))) {
  const onPrepare = vi.fn(async (_edits: { decisions?: { action: string }[] }): Promise<never> => { throw "review_required"; });
  const view = render(<ReviewWorkspace {...props} draft={shown} onDecideNames={onDecideNames} onPrepare={onPrepare} />);
  return { view, onDecideNames, onPrepare };
}
const sections = () => within(screen.getByRole("region", { name: "Autres informations" }));
const line = (value: string) => within(sections().getByRole("button", { name: value }).closest("li")!);

it("lists the three sections, birth-like dates first", () => {
  show();
  const summaries = [...screen.getByRole("region", { name: "Autres informations" }).querySelectorAll("summary")]
    .map(item => item.textContent);
  expect(summaries).toEqual(["À vérifier (1)", "Informations remplacées (2)", "Laissé en clair (2)", "Autres valeurs (1)"]);
  expect(within(sections().getByRole("group", { name: "Dates peut-être de naissance" })).getByRole("button", { name: "9 juin 2021" })).toBeTruthy();
  expect(line("Belrive").getByText("Valmont")).toBeTruthy();
});

it("answers a whole group of questions at once and can take the answer back", async () => {
  const { onPrepare, onDecideNames } = show();
  fireEvent.click(line("Lot").getByRole("button", { name: "Remplacer" }));
  await waitFor(() => expect(onPrepare.mock.lastCall?.[0].decisions).toEqual([{ action: "separate" }, { action: "separate" }]));
  expect(sections().getByText("À vérifier (0)")).toBeTruthy();
  fireEvent.click(line("Lot").getByRole("button", { name: "Remplacer" }));
  expect(sections().getByText("À vérifier (1)")).toBeTruthy();
  expect(onDecideNames).not.toHaveBeenCalled();
});

it("sends one native call to keep, replace or declare, keeping the answers already given", async () => {
  for (const [click, expected] of [
    [() => fireEvent.click(line("Belrive").getByRole("button", { name: "Laisser en clair" })),
      { action: "keep_value", ...belrive[0] }],
    [() => fireEvent.click(line("9 juin 2021").getByRole("button", { name: "Remplacer" })),
      { action: "replace_kept", ...at("9 juin 2021") }],
    [() => fireEvent.click(screen.getByRole("button", { name: "C’est un lieu" })),
      { action: "declare_place", ...at("Zorvany") }],
    [() => fireEvent.click(screen.getByRole("button", { name: "C’est un organisme" })),
      { action: "declare_organization", ...at("Zorvany") }],
  ] as const) {
    const onDecideNames = vi.fn(async (actions: NameAction[]): Promise<NameDecisionResult> =>
      ({ ...reply(map, actions), decisions: [{ action: "keep" }, { action: "keep" }] }));
    show(draft(), onDecideNames);
    fireEvent.click(line("Lot").getByRole("button", { name: "Laisser en clair" }));
    click();
    await waitFor(() => expect(onDecideNames).toHaveBeenCalledOnce());
    expect(onDecideNames).toHaveBeenCalledWith([expected], [{ action: "keep" }, { action: "keep" }]);
    await waitFor(() => expect(sections().getByText("À vérifier (0)")).toBeTruthy());
    cleanup();
  }
});

it("offers to restore what the user kept or replaced", () => {
  const keep: NameAction = { action: "keep_value", ...belrive[0] };
  const replace: NameAction = { action: "replace_kept", ...at("9 juin 2021") };
  const changed: NameMap = { ...map,
    replaced: [{ kind: "date", original: "9 juin 2021", replacement: "3 juin 2021", occurrences: [at("9 juin 2021")], canKeep: true }],
    kept: [{ original: "Belrive", reason: "user_kept", occurrences: belrive, canReplace: false }] };
  const { onDecideNames } = show(draft(changed, { nameDecisions: [keep, replace] }));
  fireEvent.click(line("Belrive").getByRole("button", { name: "Rétablir" }));
  expect(onDecideNames).toHaveBeenLastCalledWith([replace], expect.anything());
  cleanup();
  const second = show(draft(changed, { nameDecisions: [keep, replace] }));
  fireEvent.click(line("9 juin 2021").getByRole("button", { name: "Rétablir" }));
  expect(second.onDecideNames).toHaveBeenLastCalledWith([keep], expect.anything());
});

it("shows one occurrence after another in its context", () => {
  show();
  const button = () => line("Belrive").getByRole("button", { name: "Belrive" });
  fireEvent.click(button());
  expect(line("Belrive").getByText("Occurrence 1 sur 2")).toBeTruthy();
  fireEvent.click(button());
  expect(line("Belrive").getByText("Occurrence 2 sur 2")).toBeTruthy();
  fireEvent.click(button());
  expect(line("Belrive").getByText("Occurrence 1 sur 2")).toBeTruthy();
});

it("disables the choices during a call, then shows a refusal and keeps the previous state", async () => {
  let refuse: (reason: string) => void = noop;
  const onDecideNames = vi.fn(() => new Promise<NameDecisionResult>((_resolve, reject) => { refuse = reject; }));
  show(draft(), onDecideNames);
  const keep = () => line("Belrive").getByRole("button", { name: "Laisser en clair" }) as HTMLButtonElement;
  fireEvent.click(keep());
  expect(keep().disabled).toBe(true);
  fireEvent.click(keep());
  expect(onDecideNames).toHaveBeenCalledOnce();
  refuse("invalid_review");
  await waitFor(() => expect(sections().getByRole("alert")).toBeTruthy());
  expect(keep().disabled).toBe(false);
  expect(line("Belrive").getByText("Valmont")).toBeTruthy();
});

it("drops a reply which arrives after the review changed", async () => {
  let answer: (result: NameDecisionResult) => void = noop;
  const onDecideNames = vi.fn(() => new Promise<NameDecisionResult>(resolve => { answer = resolve; }));
  const { view, onPrepare } = show(draft(), onDecideNames);
  fireEvent.click(line("Belrive").getByRole("button", { name: "Laisser en clair" }));
  view.rerender(<ReviewWorkspace {...props} draft={draft(map, { token: "another-review" })}
    onDecideNames={onDecideNames} onPrepare={onPrepare} />);
  answer({ ...reply(map, []), decisions: [{ action: "keep" }, { action: "keep" }] });
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(sections().getByText("À vérifier (1)")).toBeTruthy();
});
