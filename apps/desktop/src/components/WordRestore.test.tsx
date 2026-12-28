// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { WordRestore, type WordActions } from "./WordRestore";
import type { WordResult } from "../types/workspace";

afterEach(cleanup);

const result: WordResult = {
  token: 7,
  name: "réponse.docx",
  values: [{ value: "Camille Exemple", count: 2 }],
  doubts: [
    { id: 0, before: "Le ", written: "05/04/84", after: ".", choices: ["12/05/84"], links: [["05/04/1984", "12/05/1984"]] },
    { id: 1, before: "Signé ", written: "G. Bastin", after: ".", choices: ["S. Exemple", "Y. Exemple"],
      links: [["Gaspard Bastin", "Simon Exemple"], ["Gisèle Bastin", "Yvonne Exemple"]] },
  ],
  untreated: [{ kind: "signature", count: 1 }],
  remaining: [],
  conflicts: 0,
};

function actions(): WordActions {
  return {
    pick: vi.fn().mockResolvedValue(result),
    save: vi.fn().mockResolvedValue({
      remaining: [{ before: "Voir ", written: "Quenot", after: "Page 1" }], conflicts: 0,
    }),
    reveal: vi.fn().mockResolvedValue(undefined),
  };
}

const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const radios = () => screen.getAllByRole<HTMLInputElement>("radio");

function shown(shownResult: WordResult | null, calls = actions()) {
  render(<WordRestore actions={calls} result={shownResult} onResult={vi.fn()} disabled={false} />);
  return calls;
}

describe("Restauration d’un document Word", () => {
  it("préselectionne rien et enregistre sans réponse", async () => {
    const calls = shown(result);
    expect(radios().some((radio) => radio.checked)).toBe(false);
    expect(screen.getByText("2 passages sans réponse resteront tels quels.")).toBeTruthy();
    expect(screen.getByText(/ne le donnez pas à une IA/)).toBeTruthy();
    expect(screen.getByText(/la signature ne sera plus valable/)).toBeTruthy();
    // One line for each person the writing may stand for.
    expect(screen.getAllByText(/Dans ce dossier/).map((line) => line.textContent)).toContain(
      "Dans ce dossier, Gisèle Bastin remplace Yvonne Exemple.");
    fireEvent.click(button("Enregistrer le document"));
    await screen.findByText("Document enregistré.");
    expect(calls.save).toHaveBeenCalledWith(7, []);
    expect(screen.getByText(/Nom de remplacement encore présent/).textContent).toContain("Voir QuenotPage 1");
    fireEvent.click(button("Ouvrir le dossier"));
    await waitFor(() => expect(calls.reveal).toHaveBeenCalledWith(7));
  });

  it("laisse les choix multiples à l’utilisateur", async () => {
    const calls = shown(result);
    fireEvent.click(button("Tout remplacer, sauf les choix multiples"));
    expect(screen.getByText("1 passage sans réponse restera tel quel.")).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: "Remplacer par Y. Exemple" }));
    fireEvent.click(button("Enregistrer le document"));
    await screen.findByText("Document enregistré.");
    expect(calls.save).toHaveBeenCalledWith(7, [{ id: 0, choice: 0 }, { id: 1, choice: 1 }]);
    // Another answer: what was saved no longer says it.
    fireEvent.click(screen.getAllByRole("radio", { name: "Laisser" })[0]);
    expect(screen.queryByText("Document enregistré.")).toBeNull();
    expect(screen.queryByRole("button", { name: "Ouvrir le dossier" })).toBeNull();
  });

  it("demande si le dossier est le bon quand rien n’est trouvé", () => {
    shown({ ...result, values: [], doubts: [], untreated: [] });
    expect(screen.getByRole("status").textContent).toContain("Est-ce le bon dossier ?");
    expect(screen.queryByRole("button", { name: "Enregistrer le document" })).toBeNull();
  });

  it("dit qu’un résultat n’a pas pu être enregistré", async () => {
    const calls = actions();
    calls.save = vi.fn().mockRejectedValue("source_changed");
    shown(result, calls);
    fireEvent.click(button("Enregistrer le document"));
    expect((await screen.findByRole("alert")).textContent).toContain("source a changé");
    expect(screen.queryByText("Document enregistré.")).toBeNull();
  });
});
