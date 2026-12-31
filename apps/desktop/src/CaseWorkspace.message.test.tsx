// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { App } from "./App";
import { textesMessage } from "./lib/textesMessage";
import type { BackendConnection, CaseView } from "./types/workspace";

afterEach(cleanup);
Object.defineProperties(HTMLDialogElement.prototype, {
  showModal: { configurable: true, value(this: HTMLDialogElement) { this.setAttribute("open", ""); } },
  close: { configurable: true, value(this: HTMLDialogElement) { this.removeAttribute("open"); } },
});

// Invented names only.
const cases = ["Dossier Belrive", "Dossier Solvaret"].map((name, at) =>
  ({ id: `${at}`, name, activeRevision: "r", lastUsedAt: at }));
const texts = textesMessage.fr;

function connection(names = true) {
  let generation = 0;
  const setMessageUnsaved = vi.fn(async () => {});
  const open = vi.fn(async (id: string | null): Promise<CaseView | null> => id === null ? null : {
    selection: { caseId: id, generation: ++generation }, case: cases[Number(id)]!, documents: [], mappingCount: 0 });
  const connect = async () => ({
    info: { mode: "native_experimental", local_only: true, real_document_processing: true, reveal_mock_file: false,
      copy_mock_file: false, copy_text: true },
    cases: {
      initialize: async () => ({ cases, issues: [] }), open,
      modelStatus: async () => ({ state: "ready", ocr: { state: "ready" }, contextual: {
        s2_portable: true, namesDictionaryAvailable: names, detection_engine: "nemo",
        nemo_detector: "gliner25_c11_names", cache: { state: "ready" }, qwen3_cache: { state: "ready" } },
        nemo: { state: "ready" } }),
      onImportProgress: async () => () => {}, onDrop: async () => () => {}, cancel: async () => {},
      ...(names && { prepareMessage: vi.fn(), setMessageUnsaved }),
    },
  }) as unknown as BackendConnection;
  return { connect, open, setMessageUnsaved };
}
const click = (name: string | RegExp) => act(async () => { fireEvent.click(screen.getByRole("button", { name })); });
const openCase = async (name: string) => {
  const found = await screen.findAllByRole("button", { name: new RegExp(name) });
  await act(async () => { fireEvent.click(found[0]!); });
};

it("numbers the three steps of a case, and writes in a case without any document", async () => {
  render(<App connect={connection().connect} />);
  await openCase("Belrive");
  for (const step of [1, 2, 3]) expect(screen.getByText(new RegExp(`^${step}\\. `))).toBeTruthy();
  await click(texts.open);
  expect(screen.getByRole("textbox", { name: texts.input })).toBeTruthy();
});

it("asks before another case loses a message which was not copied", async () => {
  const { connect, open, setMessageUnsaved } = connection();
  render(<App connect={connect} />);
  await openCase("Belrive");
  await click(texts.open);
  await act(async () => {
    fireEvent.change(screen.getByRole("textbox", { name: texts.input }), { target: { value: "Bonjour Zorvane" } });
  });
  expect(setMessageUnsaved).toHaveBeenLastCalledWith(true);
  await openCase("Solvaret");
  expect(screen.getByText(texts.leaveTitle)).toBeTruthy();
  expect(open).toHaveBeenCalledOnce();
  await click(texts.stay);
  expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: texts.input }).value).toBe("Bonjour Zorvane");
  await openCase("Solvaret");
  await click(texts.leave);
  expect(open).toHaveBeenCalledTimes(2);
  expect(setMessageUnsaved).toHaveBeenLastCalledWith(false);
  expect(screen.queryByDisplayValue("Bonjour Zorvane")).toBeNull();
});

it("shows neither steps nor message without the names version", async () => {
  render(<App connect={connection(false).connect} />);
  await openCase("Belrive");
  expect(screen.queryByRole("button", { name: texts.open })).toBeNull();
  expect(screen.queryByText(/^1\. /)).toBeNull();
});
