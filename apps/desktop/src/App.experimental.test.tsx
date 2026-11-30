// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import type { ExperimentalBackend, NativeDropEvent, ReviewDraft, SessionSummary, WorkspaceBackend } from "./types/workspace";

const session: SessionSummary = {
  id: "txt-00000001", original_filename: "synthetique.txt", anonymized_filename: "synthetique.anon.txt",
  created_at: "2026-11-29T18:00:00Z", masked_count: 1, file_kind: "txt", exported: false,
};
const text = "📎 Éloïse\r\nValeur";
const draft: ReviewDraft = {
  token: session.id, filename: session.original_filename, text,
  entities: [{ index: 0, start: 5, end: 13, category: "person", source: "model" }],
};
const secondSession = { ...session, id: "txt-00000002", original_filename: "second.txt" };
let drop: (payload: NativeDropEvent<string>) => void;

function backend(): WorkspaceBackend & { experimental: ExperimentalBackend } {
  return {
    info: {
      mode: "native_experimental", local_only: true, real_document_processing: true,
      reveal_mock_file: false, copy_mock_file: false, copy_text: true,
    },
    async listSessions() { return []; },
    experimental: {
      modelStatus: vi.fn().mockResolvedValue({ state: "ready" }),
      retryModel: vi.fn().mockResolvedValue(undefined),
      pickReview: vi.fn().mockResolvedValue(draft.token),
      review: vi.fn(async (token) => token ? draft : null),
      approve: vi.fn().mockResolvedValue(session),
      cancel: vi.fn().mockResolvedValue(undefined),
      select: vi.fn().mockResolvedValue(1),
      exportFile: vi.fn().mockResolvedValue({ ...session, exported: true }),
      async onDrop(handler) { drop = handler; return () => {}; },
    },
    deanonymize: vi.fn(async (_, input) => ({
      plain_text: input, segments: [{ text: input, is_restored: true, original_pseudonym: "Léo" }], restored_count: 1,
    })),
    deleteSession: vi.fn().mockResolvedValue(undefined),
    reveal: vi.fn().mockResolvedValue(undefined),
    copyFile: vi.fn().mockResolvedValue(undefined),
    copyText: vi.fn().mockResolvedValue(undefined),
  };
}

function button(name: string | RegExp) {
  return screen.getByRole<HTMLButtonElement>("button", { name });
}

beforeEach(() => {
  Object.defineProperties(HTMLDialogElement.prototype, {
    showModal: { configurable: true, value(this: HTMLDialogElement) { this.setAttribute("open", ""); } },
    close: { configurable: true, value(this: HTMLDialogElement) { this.removeAttribute("open"); } },
  });
});
afterEach(cleanup);

describe("experimental TXT workspace", () => {
  it("surfaces model failure and leaves the empty real workspace blocked", async () => {
    const service = backend();
    vi.mocked(service.experimental.modelStatus).mockResolvedValue({ state: "failed", error: "model_invalid" });
    render(<App connect={async () => service} />);
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("Ressources du moteur non conformes"));
    expect(button(/Glisser un fichier TXT/).disabled).toBe(true);
    expect(screen.getByText("Aucun dossier récent")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Tester un exemple" })).toBeNull();
    expect(service.experimental.pickReview).not.toHaveBeenCalled();
  });

  it("shows download progress and retries failed provisioning without enabling import early", async () => {
    const service = backend();
    vi.mocked(service.experimental.modelStatus)
      .mockResolvedValueOnce({ state: "downloading", received: 25, total: 100 })
      .mockResolvedValueOnce({ state: "failed", error: "model_download" });
    render(<App connect={async () => service} />);
    expect(await screen.findByRole("progressbar")).toHaveProperty("value", 25);
    expect(button(/Glisser un fichier TXT/).disabled).toBe(true);
    await screen.findByRole("alert");
    fireEvent.click(button("Réessayer le chargement"));
    await screen.findByText("Moteur local prêt · CPU");
    expect(service.experimental.retryModel).toHaveBeenCalledOnce();
    expect(button(/Glisser un fichier TXT/).disabled).toBe(false);
  });

  it("reviews a native drop, converts emoji and CRLF offsets, and gates export and clipboard", async () => {
    const service = backend();
    render(<App connect={async () => service} />);
    await screen.findByText("Moteur local prêt · CPU");
    act(() => {
      drop({ status: "started" });
      drop({ status: "finished", result: { Ok: draft.token } });
    });
    const dialog = await screen.findByRole("dialog");
    const preview = within(dialog).getByLabelText("Texte original");
    expect(preview.textContent).toBe(text);
    expect(preview.querySelector("mark")?.textContent).toBe("Éloïse");
    expect(screen.queryByRole("button", { name: "Exporter le TXT" })).toBeNull();
    fireEvent.click(within(dialog).getByRole("checkbox"));
    expect(button("Confirmer les substitutions").disabled).toBe(true);
    const range = document.createRange();
    const node = preview.lastChild!;
    const value = node.textContent!;
    range.setStart(node, value.indexOf("Valeur"));
    range.setEnd(node, value.length);
    window.getSelection()!.addRange(range);
    fireEvent.click(button("Ajouter la sélection"));
    expect(button("Confirmer les substitutions").disabled).toBe(false);
    fireEvent.click(button("Confirmer les substitutions"));
    await waitFor(() => expect(button("Exporter le TXT").disabled).toBe(false));
    expect(service.experimental.approve).toHaveBeenCalledWith(draft.token, {
      excluded: [0], added: [{ start: 15, end: 21, category: "person" }],
    });
    expect(button("Copier le fichier").disabled).toBe(true);
    expect(button("Ouvrir le dossier").disabled).toBe(true);
    fireEvent.click(button("Exporter le TXT"));
    await screen.findByText("Fichier TXT exporté.");
    expect(service.experimental.exportFile).toHaveBeenCalledWith(session.id, 1);
    fireEvent.click(button("Copier le fichier"));
    await screen.findByText("Fichier TXT copié dans le presse-papiers.");
    expect(service.copyFile).toHaveBeenCalledWith(session.id, 1);
    fireEvent.change(screen.getByRole("textbox", { name: "Réponse IA" }), { target: { value: "Léo" } });
    await within(screen.getByRole("region", { name: "Texte restauré" })).findByText("Léo");
    fireEvent.click(button("Copier le résultat"));
    await screen.findByText("Résultat copié.");
    expect(service.copyText).toHaveBeenCalledWith(session.id, "Léo", 1);
  });

  it("keeps the dialog open after review failure and releases the draft on cancellation", async () => {
    const service = backend();
    vi.mocked(service.experimental.approve).mockRejectedValue("invalid_review");
    render(<App connect={async () => service} />);
    await screen.findByText("Moteur local prêt · CPU");
    fireEvent.click(button(/Glisser un fichier TXT/));
    await screen.findByRole("dialog");
    fireEvent.click(button("Confirmer les substitutions"));
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("sans espace"));
    expect(screen.queryByRole("button", { name: "Exporter le TXT" })).toBeNull();
    fireEvent.click(button("Annuler la revue"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(service.experimental.cancel).toHaveBeenCalledWith(draft.token);
  });

  it("rejects an Office drop without opening a review", async () => {
    const service = backend();
    render(<App connect={async () => service} />);
    await screen.findByText("Moteur local prêt · CPU");
    act(() => drop({ status: "finished", result: { Err: "unsupported_file" } }));
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("Seuls les fichiers TXT"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(service.experimental.approve).not.toHaveBeenCalled();
  });

  it("recovers a committed draft when loading its review fails once", async () => {
    const service = backend();
    vi.mocked(service.experimental.review).mockImplementation(async (token) => {
      if (token) throw "processing_failed";
      return null;
    });
    render(<App connect={async () => service} />);
    await screen.findByText("Moteur local prêt · CPU");
    await waitFor(() => expect(service.experimental.review).toHaveBeenCalledWith(null));
    vi.mocked(service.experimental.review).mockImplementation(async (token) => {
      if (token) throw "processing_failed";
      return draft;
    });
    fireEvent.click(button(/Glisser un fichier TXT/));
    expect(await screen.findByRole("dialog")).toBeTruthy();
    fireEvent.click(button("Annuler la revue"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("retries Save As after cancellation and keeps an unrelated busy drop from replacing its feedback", async () => {
    const service = backend();
    service.listSessions = async () => [session];
    let cancelSave!: () => void;
    vi.mocked(service.experimental.exportFile).mockReturnValueOnce(new Promise((resolve) => {
      cancelSave = () => resolve(null);
    }));
    render(<App connect={async () => service} />);
    await screen.findByText("Moteur local prêt · CPU");
    fireEvent.click(button("Exporter le TXT"));
    act(() => {
      drop({ status: "started" });
      drop({ status: "finished", result: { Err: "busy" } });
    });
    expect(screen.queryByRole("alert")).toBeNull();
    await act(async () => cancelSave());
    expect(screen.getByText("Export annulé.")).toBeTruthy();
    expect(button("Copier le fichier").disabled).toBe(true);
    fireEvent.click(button("Exporter le TXT"));
    await screen.findByText("Fichier TXT exporté.");
    expect(service.experimental.exportFile).toHaveBeenCalledTimes(2);
    expect(button("Copier le fichier").disabled).toBe(false);
  });

  it("clears pasted text on case changes and drops late restoration results", async () => {
    const service = backend();
    service.listSessions = async () => [session, secondSession];
    let finish!: (value: Awaited<ReturnType<WorkspaceBackend["deanonymize"]>>) => void;
    vi.mocked(service.deanonymize).mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
    render(<App connect={async () => service} />);
    await screen.findByText("Moteur local prêt · CPU");
    const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Réponse IA" });
    fireEvent.change(input, { target: { value: "Valeur du premier dossier" } });
    await waitFor(() => expect(service.deanonymize).toHaveBeenCalledTimes(1));
    fireEvent.click(button(secondSession.original_filename));
    expect(input.value).toBe("");
    await act(async () => finish({ plain_text: "Ancienne identité", segments: [{ text: "Ancienne identité", is_restored: true, original_pseudonym: null }], restored_count: 1 }));
    expect(screen.queryByText("Ancienne identité")).toBeNull();
    expect(button("Copier le résultat").disabled).toBe(true);
    expect(service.deanonymize).toHaveBeenCalledTimes(1);
  });

  it("keeps reset pending until Rust confirms deletion, then starts with a clear case", async () => {
    const service = backend();
    service.listSessions = async () => [session, secondSession];
    let finish!: () => void;
    vi.mocked(service.deleteSession).mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
    render(<App connect={async () => service} />);
    await screen.findByText("Moteur local prêt · CPU");
    const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Réponse IA" });
    fireEvent.change(input, { target: { value: "Valeur du premier dossier" } });
    fireEvent.click(button("Réinitialiser le dossier"));
    expect(service.deleteSession).not.toHaveBeenCalled();
    fireEvent.click(button("Supprimer"));
    expect(service.deleteSession).toHaveBeenCalledWith(session.id);
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(button("Supprimer").disabled).toBe(true);
    expect(button(secondSession.original_filename).disabled).toBe(true);
    await act(async () => finish());
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByText("Aucun dossier sélectionné")).toBeTruthy();
    expect(input.value).toBe("");
    expect(input.disabled).toBe(true);
    expect(button(secondSession.original_filename).disabled).toBe(false);
    expect(service.experimental.select).toHaveBeenLastCalledWith(null);
  });

  it("keeps the active case and the confirmation available after reset fails", async () => {
    const service = backend();
    service.listSessions = async () => [session];
    vi.mocked(service.deleteSession).mockRejectedValueOnce("processing_failed");
    render(<App connect={async () => service} />);
    await screen.findByText("Moteur local prêt · CPU");
    fireEvent.click(button("Réinitialiser le dossier"));
    fireEvent.click(button("Supprimer"));
    const dialog = screen.getByRole("dialog");
    expect(await within(dialog).findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("demande locale"));
    expect(button("Supprimer").disabled).toBe(false);
    fireEvent.click(button("Annuler"));
    expect(button(session.original_filename).getAttribute("aria-current")).toBe("true");
    expect(button("Exporter le TXT").disabled).toBe(false);
  });
});
