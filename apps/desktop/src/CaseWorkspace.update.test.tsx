// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "./App";
import { RECORDING_SCREEN } from "./audio/events";
import { textes } from "./lib/textes";
import { textesMessage } from "./lib/textesMessage";
import type { UpdateStatus } from "./types/update";
import type { BackendConnection } from "./types/workspace";

const labels = textes.fr.update;
const item = { id: "a", name: "Dossier Belrive", activeRevision: "r", lastUsedAt: 0 };
const selection = { caseId: item.id, generation: 1 };

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  Object.defineProperties(HTMLDialogElement.prototype, {
    showModal: { configurable: true, value(this: HTMLDialogElement) { this.setAttribute("open", ""); } },
    close: { configurable: true, value(this: HTMLDialogElement) { this.removeAttribute("open"); } },
  });
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

type Said = UpdateStatus extends infer S ? S extends UpdateStatus ? Omit<S, "check_at_startup"> : never : never;
const available: Said = { state: "available", version: "1.1.0", refused: false };

function start(said: Said, imported: unknown = null) {
  let status = { check_at_startup: true, ...said } as UpdateStatus;
  const answer = async () => status;
  const become = (next: Said, atStartup = status.check_at_startup) => {
    status = { check_at_startup: atStartup, ...next } as UpdateStatus;
  };
  const update = {
    status: vi.fn(answer), check: vi.fn(answer), download: vi.fn(answer), cancel: vi.fn(answer),
    setCheckAtStartup: vi.fn(async (enabled: boolean) => (status = { ...status, check_at_startup: enabled })),
  };
  const connect = async () => ({
    info: { mode: "native_experimental", local_only: true, real_document_processing: true, reveal_mock_file: false,
      copy_mock_file: false, copy_text: true },
    cases: {
      update,
      initialize: async () => ({ cases: [item], issues: [] }),
      open: async () => ({ selection, case: item, documents: [], mappingCount: 0 }),
      modelStatus: async () => ({ state: "ready", ocr: { state: "ready" }, nemo: { state: "ready" }, contextual: {
        s2_portable: true, namesDictionaryAvailable: true, detection_engine: "nemo",
        nemo_detector: "gliner25_c11_names", cache: { state: "ready" }, qwen3_cache: { state: "ready" } } }),
      onImportProgress: async () => () => {}, onDrop: async () => () => {}, cancel: async () => {},
      prepareMessage: vi.fn(), setMessageUnsaved: vi.fn(async () => {}),
      pickDocument: async () => imported,
    },
  }) as unknown as BackendConnection;
  render(<App connect={connect} />);
  return { update, become };
}

/** Lets the pending answers and one poll happen. */
const settle = () => act(async () => { await vi.advanceTimersByTimeAsync(250); });
const click = async (name: string) => {
  await act(async () => { fireEvent.click(screen.getByRole("button", { name })); });
};
const banner = () => within(screen.getByRole("region", { name: labels.title }));
const shown = () => document.querySelector(".update-banner:not(.empty)");
const openCase = async () => {
  const found = await screen.findAllByRole("button", { name: /Belrive/ });
  await act(async () => { fireEvent.click(found[0]!); });
};
const text = () => shown()?.textContent ?? "";

it("offers a version, which can be put off for the session", async () => {
  const { update } = start(available);
  await settle();
  expect(banner().getByRole("status").textContent).toBe("PseudoCraft 1.1.0 est disponible.");
  expect(document.activeElement).toBe(document.body);
  await click(labels.later);
  expect(shown()).toBeNull();
  // Put off, not forgotten: the settings still offer it, and nothing was polled.
  await click(textes.fr.settings);
  expect(screen.getByText("PseudoCraft 1.1.0 est disponible.")).toBeTruthy();
  expect(update.status).toHaveBeenCalledOnce();
});

it("says that a version did not start last time", async () => {
  start({ state: "available", version: "1.1.0", refused: true });
  await settle();
  expect(text()).toContain("La version 1.1.0 n’a pas démarré la dernière fois.");
});

it("follows a download without announcing each percent, then can cancel", async () => {
  const { update, become } = start(available);
  await settle();
  become({ state: "downloading", version: "1.1.0", received: 42, total: 100 });
  await click(labels.install);
  expect(banner().getByRole("status").textContent).toBe("Téléchargement de PseudoCraft 1.1.0…");
  expect(text()).toContain("42\u00a0%");
  expect(shown()!.querySelector("progress")!.getAttribute("aria-hidden")).toBe("true");
  become({ state: "downloading", version: "1.1.0", received: 80, total: 100 });
  await settle();
  expect(text()).toContain("80\u00a0%");
  await click(textes.fr.cancel);
  expect(update.cancel).toHaveBeenCalledOnce();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: textes.fr.cancel }).disabled).toBe(true);
  become(available);
  await settle();
  expect(screen.getByRole("button", { name: labels.install })).toBeTruthy();
});

it("goes from preparation to ready, then stops asking", async () => {
  const { update, become } = start({ state: "preparing", version: "1.1.0" });
  await settle();
  expect(banner().getByRole("status").textContent).toBe("Préparation de la mise à jour…");
  expect(screen.getByRole("button", { name: textes.fr.cancel })).toBeTruthy();
  become({ state: "ready", version: "1.1.0" });
  await settle();
  expect(text()).toBe("PseudoCraft 1.1.0 est prêt. Fermez PseudoCraft, puis relancez-le.");
  expect(shown()!.querySelector("button")).toBeNull();
  const asked = update.status.mock.calls.length;
  await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
  expect(update.status).toHaveBeenCalledTimes(asked);
});

it("shows what a startup check found while it was under way", async () => {
  const { become } = start({ state: "checking" });
  await settle();
  expect(shown()).toBeNull();
  become(available);
  await settle();
  expect(text()).toContain("PseudoCraft 1.1.0 est disponible.");
});

it.each([
  ["network", "Le téléchargement n’a pas abouti. Vérifiez votre connexion.", true],
  ["disk_full", "Il n’y a pas assez de place sur le disque. Libérez-en, puis réessayez.", true],
  ["not_writable", "PseudoCraft ne peut pas écrire dans son dossier. Déplacez le dossier de PseudoCraft, par exemple dans Documents, puis réessayez.", false],
  ["invalid", "Le fichier reçu n’est pas conforme. Rien n’a été installé.", true],
  ["busy", labels.failures.busy, true],
  ["other", labels.failures.other, true],
] as const)("says why a download failed: %s", async (reason, sentence, retry) => {
  const { update } = start({ state: "failed", reason });
  await settle();
  expect(banner().getByRole("status").textContent).toBe(sentence);
  expect(Boolean(screen.queryByRole("button", { name: labels.retry }))).toBe(retry);
  if (retry) {
    await click(labels.retry);
    expect(update.download).toHaveBeenCalledOnce();
  }
});

it.each(["idle", "up_to_date", "check_failed"] as const)("has no banner when %s", async (state) => {
  start({ state });
  await settle();
  expect(shown()).toBeNull();
});

it("shows neither banner nor settings where updates are unavailable", async () => {
  start({ state: "unavailable" });
  await settle();
  expect(screen.queryByRole("region", { name: labels.title })).toBeNull();
  await click(textes.fr.settings);
  expect(screen.queryByRole("region", { name: labels.title })).toBeNull();
});

it("stays away from the message, the recording screens, a review and an OCR correction", async () => {
  start(available);
  await openCase();
  await settle();
  expect(shown()).toBeTruthy();
  await act(async () => { window.dispatchEvent(new CustomEvent(RECORDING_SCREEN, { detail: true })); });
  expect(shown()).toBeNull();
  await act(async () => { window.dispatchEvent(new CustomEvent(RECORDING_SCREEN, { detail: false })); });
  expect(shown()).toBeTruthy();
  await click(textesMessage.fr.open);
  expect(shown()).toBeNull();
});

it.each([
  ["a review", { kind: "review", review: { token: "t", filename: "synthétique.txt", text: "Valeur", selection,
    revisionId: "r", entities: [] } }],
  ["an OCR correction", { kind: "ocr", page: { sessionId: 1, pageVersion: 1, page: 0, pageCount: 1, image: "AA==",
    lines: [], notices: [], coverage: "needs_review" } }],
])("is absent during %s", async (_, imported) => {
  start(available, imported);
  await openCase();
  await settle();
  expect(shown()).toBeTruthy();
  await click(textes.fr.choose);
  await settle();
  expect(shown()).toBeNull();
});

it("checks on demand from the settings and says the result", async () => {
  const { update, become } = start({ state: "idle" });
  await settle();
  await click(textes.fr.settings);
  expect(screen.getByRole<HTMLInputElement>("checkbox", { name: labels.atStartup }).checked).toBe(true);
  expect(screen.getByText(labels.atStartupNote)).toBeTruthy();
  become({ state: "checking" });
  await click(labels.checkNow);
  expect(update.check).toHaveBeenCalledOnce();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.checkNow }).disabled).toBe(true);
  become({ state: "up_to_date" });
  await settle();
  expect(screen.getByText("PseudoCraft est à jour.")).toBeTruthy();
  become({ state: "check_failed" });
  await click(labels.checkNow);
  expect(screen.getByText("Impossible de vérifier pour le moment.")).toBeTruthy();
});

it("saves the setting, and never shows a failed save as saved", async () => {
  const { update } = start({ state: "idle" });
  await settle();
  await click(textes.fr.settings);
  const box = () => screen.getByRole<HTMLInputElement>("checkbox", { name: labels.atStartup });
  await act(async () => { fireEvent.click(box()); });
  expect(update.setCheckAtStartup).toHaveBeenLastCalledWith(false);
  expect(box().checked).toBe(false);
  update.setCheckAtStartup.mockRejectedValueOnce("other");
  await act(async () => { fireEvent.click(box()); });
  expect(box().checked).toBe(false);
  expect(screen.getByRole("alert").textContent).toBe(labels.saveFailed);
});
