// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { createBrowserBackend } from "./lib/browserMock";
import type { DeanonymizeResult, NativeDropEvent, WorkspaceBackend } from "./types/workspace";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function openApp(backend: WorkspaceBackend = createBrowserBackend(0)) {
  render(<App connect={async () => backend} />);
  await screen.findByText("Mode démonstration — aucune anonymisation réelle");
  return backend;
}

function responseInput() {
  return screen.getByRole("textbox", { name: "Réponse IA" });
}

function output() {
  return within(screen.getByRole("region", { name: "Texte restauré" }));
}

function button(name: string) {
  return screen.getByRole<HTMLButtonElement>("button", { name });
}

describe("desktop workspace", () => {
  it("creates, selects and deletes a demo session through the UI", async () => {
    await openApp();
    fireEvent.change(screen.getByLabelText("Choisir un fichier"), {
      target: { files: [new File(["texte privé"], "Exemple.TXT")] },
    });
    const session = await screen.findByRole("button", { name: "Exemple.TXT" });
    expect(session.getAttribute("aria-current")).toBe("true");
    expect(screen.getByText("DEMONSTRATION-1.txt")).toBeTruthy();
    expect(button("Copier le fichier").disabled).toBe(true);
    expect(button("Ouvrir le dossier").disabled).toBe(true);
    // jsdom omits the modal API. Chromium smoke exercises the real modal.
    Object.defineProperties(HTMLDialogElement.prototype, {
      showModal: { configurable: true, value(this: HTMLDialogElement) { this.setAttribute("open", ""); } },
      close: { configurable: true, value(this: HTMLDialogElement) { this.removeAttribute("open"); } },
    });
    fireEvent.click(button("Supprimer Exemple.TXT"));
    const dialog = screen.getByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Annuler" }));
    expect(screen.getByRole("button", { name: "Exemple.TXT" })).toBeTruthy();
    fireEvent.click(button("Supprimer Exemple.TXT"));
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Supprimer" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Exemple.TXT" })).toBeNull());
    expect(button("Contrat_Client.docx").getAttribute("aria-current")).toBe("true");
  });

  it("restores live text without changing unmatched whitespace", async () => {
    await openApp();
    fireEvent.change(responseInput(), { target: { value: "  Camille Laurent\nAtlas Conseil " } });
    const highlight = await output().findByText("Maëlle Delaunay");
    expect(highlight.tagName).toBe("MARK");
    expect(highlight.getAttribute("title")).toBe("Camille Laurent");
    expect(screen.getByRole("region", { name: "Texte restauré" }).textContent)
      .toBe("  Maëlle Delaunay\nÉquinoxe Juridique ");
    expect(screen.getByText("2 occurrences restaurées")).toBeTruthy();
    fireEvent.click(button("Effacer"));
    expect(button("Copier le résultat").disabled).toBe(true);
    fireEvent.click(button("Tester un exemple"));
    expect(await output().findByText("Me Élise Bérard")).toBeTruthy();
  });

  it("reports unsupported file drops and leaves the active session intact", async () => {
    await openApp();
    fireEvent.drop(screen.getByRole("button", { name: /Glisser un fichier/ }), {
      dataTransfer: { files: [new File([], "Hors-format.pdf")] },
    });
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("Format non pris en charge"));
    expect(button("Contrat_Client.docx").getAttribute("aria-current")).toBe("true");
  });

  it("reports IPC errors and handles a cancelled native selection", async () => {
    const browser = createBrowserBackend(0);
    const pickFile = vi.fn().mockResolvedValueOnce(null).mockRejectedValueOnce("processing_failed");
    await openApp({ ...browser, info: { ...browser.info, mode: "native_mock" }, pickFile });
    fireEvent.click(screen.getByRole("button", { name: /Glisser un fichier/ }));
    await waitFor(() => expect(screen.queryByText("Anonymisation locale en cours…")).toBeNull());
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Glisser un fichier/ }));
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("Réessayez"));
  });

  it("handles native drop status and uses the returned synthetic session", async () => {
    const browser = createBrowserBackend(0);
    let acceptDrop!: (result: NativeDropEvent) => void;
    await openApp({
      ...browser,
      info: { ...browser.info, mode: "native_mock" },
      async onNativeDrop(handler) {
        acceptDrop = handler;
        return () => {};
      },
    });
    await waitFor(() => expect(acceptDrop).toBeTypeOf("function"));
    act(() => acceptDrop({ status: "started" }));
    expect(screen.getByText("Anonymisation locale en cours…")).toBeTruthy();
    const session = await browser.processFileName!("Déposé.docx");
    act(() => acceptDrop({ status: "finished", result: { Ok: session } }));
    expect(button("Déposé.docx").getAttribute("aria-current")).toBe("true");
    expect(screen.queryByText("Anonymisation locale en cours…")).toBeNull();
  });

  it("discards in-flight results after a session and input change", async () => {
    const backend = createBrowserBackend(0);
    let finishOld!: (result: DeanonymizeResult) => void;
    const slow = new Promise<DeanonymizeResult>((resolve) => { finishOld = resolve; });
    const delegate = vi.fn(backend.deanonymize);
    const deanonymize = vi.fn<WorkspaceBackend["deanonymize"]>()
      .mockResolvedValueOnce(await backend.deanonymize("contrat", "Camille Laurent"))
      .mockReturnValueOnce(slow).mockImplementation(delegate);
    await openApp({ ...backend, deanonymize });
    fireEvent.change(responseInput(), { target: { value: "Camille Laurent" } });
    await output().findByText("Maëlle Delaunay");
    fireEvent.change(responseInput(), { target: { value: "Atlas Conseil" } });
    expect(button("Copier le résultat").disabled).toBe(true);
    await waitFor(() => expect(deanonymize).toHaveBeenCalledTimes(2));
    fireEvent.click(button("Budget_2026.xlsx"));
    expect(screen.getByText("Le dictionnaire actif a changé.")).toBeTruthy();
    expect(button("Copier le résultat").disabled).toBe(true);
    await output().findByText("Cèdre Gestion");
    await act(async () => finishOld(await backend.deanonymize("contrat", "Atlas Conseil")));
    expect(output().queryByText("Équinoxe Juridique")).toBeNull();
    expect(output().getByText("Cèdre Gestion")).toBeTruthy();
  });

  it("reports clipboard failure and confirms only successful plain-text copying", async () => {
    const writeText = vi.fn().mockRejectedValueOnce(new Error("Denied")).mockResolvedValueOnce(undefined);
    vi.stubGlobal("navigator", { clipboard: { writeText } });
    try {
      await openApp();
      fireEvent.change(responseInput(), { target: { value: "Camille Laurent" } });
      await output().findByText("Maëlle Delaunay");
      fireEvent.click(button("Copier le résultat"));
      expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("Impossible de copier"));
      expect(screen.queryByText("Résultat copié.")).toBeNull();
      fireEvent.click(button("Copier le résultat"));
      expect(await screen.findByText("Résultat copié.")).toBeTruthy();
      expect(writeText.mock.calls).toEqual([["Maëlle Delaunay"], ["Maëlle Delaunay"]]);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
