// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { DocumentRecord } from "../types/workspace";
import { CaseHistory, exportedFiles } from "./CaseHistory";

const exportRecord = {
  error: null, id: "latest", revisionId: "private-revision", state: "published",
  sourceName: "Dossier fictif.txt", destinationPath: "C:\\Sorties\\dossier.anon.md",
  format: "txt", outputFormat: "md", processedAt: Date.parse("2026-12-08T11:00:00Z"),
  substitutions: 2, canEditMappings: true,
} satisfies DocumentRecord;

afterEach(cleanup);

it("prioritizes the last published export, keeps verification in details, and exposes the new-document action", () => {
  const onAction = vi.fn(), onReopen = vi.fn(), onImport = vi.fn();
  render(<CaseHistory disabled={false} importDisabled={false} checks={{}}
    documents={[
      exportRecord,
      { ...exportRecord, id: "pending", state: "ready", sourceName: "En cours.txt", processedAt: exportRecord.processedAt + 1 },
      { ...exportRecord, id: "older", sourceName: "Ancien document.txt", processedAt: exportRecord.processedAt - 77_000, canEditMappings: false },
    ]} onAction={onAction} onReopen={onReopen} onImport={onImport} />);

  const latest = screen.getByText("Dernier export du dossier").closest("li")!;
  expect(within(latest).getByText(exportRecord.sourceName)).toBeTruthy();
  expect(within(latest).getByText(/ · dossier\.anon\.md$/)).toBeTruthy();
  expect(screen.queryByText("private-revision")).toBeNull();
  const details = latest.querySelector("details")!;
  expect(details.open).toBe(false);
  expect(within(latest.querySelector(".result-actions")!).getAllByRole("button").map((b) => b.textContent?.trim()))
    .toEqual(["Modifier les mappings", "Ouvrir le dossier", "Copier le fichier"]);
  expect(onAction).not.toHaveBeenCalled();
  fireEvent.click(within(latest).getByRole("button", { name: "Modifier les mappings" }));
  expect(onReopen).toHaveBeenCalledWith(exportRecord.id);

  fireEvent.click(within(details).getByText("Informations de traitement"));
  expect(details.open).toBe(true);
  fireEvent.click(within(details).getByRole("button", { name: "Vérifier le fichier" }));
  expect(onAction).toHaveBeenCalledWith("verify", exportRecord.id);
  expect(screen.getByText(/la revue de cette copie n’a pas été conservée/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Nouveau document" }));
  expect(onImport).toHaveBeenCalledTimes(1);
});

it("leads a copy saved from a names review back to that review", () => {
  const onReopen = vi.fn();
  render(<CaseHistory disabled={false} importDisabled={false} checks={{}} onAction={vi.fn()} onImport={vi.fn()}
    onReopen={onReopen} documents={[{ ...exportRecord, namesReview: true }]} />);
  expect(screen.queryByRole("button", { name: "Modifier les mappings" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Corriger cette copie" }));
  expect(onReopen).toHaveBeenCalledWith(exportRecord.id);
});

it("never aims a file action of a replaced copy at the newer file", () => {
  const onReopen = vi.fn();
  render(<CaseHistory disabled={false} importDisabled={false} checks={{}} onAction={vi.fn()} onImport={vi.fn()}
    onReopen={onReopen} documents={[{ ...exportRecord, replaced: true }]} />);
  expect(screen.getByText(/Remplacée par une copie plus récente/)).toBeTruthy();
  for (const name of ["Ouvrir le dossier", "Copier le fichier", "Vérifier le fichier"]) {
    expect(screen.queryByRole("button", { name, hidden: true })).toBeNull();
  }
  fireEvent.click(screen.getByRole("button", { name: "Modifier les mappings" }));
  expect(onReopen).toHaveBeenCalledWith(exportRecord.id);
});

it("names the words a copy still shows after the case hid them, beside its correction", () => {
  const onReopen = vi.fn();
  render(<CaseHistory disabled={false} importDisabled={false} checks={{}} onAction={vi.fn()} onImport={vi.fn()}
    onReopen={onReopen}
    documents={[{ ...exportRecord, namesReview: true, readableSince: ["Zorvany", "Quorlune"] }]} />);
  expect(screen.getByRole("note").textContent)
    .toContain("restent lisibles dans cette copie : Zorvany, Quorlune.");
  fireEvent.click(screen.getByRole("button", { name: "Corriger cette copie" }));
  expect(onReopen).toHaveBeenCalledWith(exportRecord.id);
});

const current = { ...exportRecord, namesReview: true } satisfies DocumentRecord;
const previous = {
  ...current, id: "previous", processedAt: current.processedAt - 3_600_000,
  replaced: true, replacedBy: current.id,
} satisfies DocumentRecord;

it("shows one card for a file, its earlier versions folded under it", () => {
  const onVisibility = vi.fn();
  const { container } = render(<CaseHistory disabled={false} importDisabled={false} checks={{}} onAction={vi.fn()}
    onImport={vi.fn()} onReopen={vi.fn()} onVisibility={onVisibility} documents={[previous, current]} />);
  expect(container.querySelectorAll("li.result-card")).toHaveLength(1);
  const versions = screen.getByText("Versions précédentes (1)").closest("details")!;
  expect(versions.open).toBe(false);
  fireEvent.click(within(versions).getByText("Versions précédentes (1)"));
  expect(within(versions).getAllByRole("button").map((b) => b.textContent)).toEqual(["Retirer de l’historique"]);
  fireEvent.click(within(versions).getByRole("button"));
  expect(onVisibility).toHaveBeenCalledWith(previous.id, true);
  expect(screen.getAllByRole("button", { name: "Corriger cette copie" })).toHaveLength(1);
  expect(exportedFiles([previous, current])).toBe(1);
});

it("hides the earlier versions of a file with its current copy", () => {
  const { container } = render(<CaseHistory disabled={false} importDisabled={false} checks={{}} onAction={vi.fn()}
    onImport={vi.fn()} onReopen={vi.fn()} onVisibility={vi.fn()}
    documents={[previous, { ...current, historyHidden: true }]} />);
  expect(screen.getByText("Afficher les exports retirés (1)")).toBeTruthy();
  expect(screen.queryByText(/Versions précédentes/)).toBeNull();
  expect(container.querySelectorAll("li.result-card")).toHaveLength(1);
});

it("keeps a correction saved under another name as its own card", () => {
  const other = { ...current, id: "other", destinationPath: "C:\\Sorties\\dossier-2.anon.md" };
  const { container } = render(<CaseHistory disabled={false} importDisabled={false} checks={{}} onAction={vi.fn()}
    onImport={vi.fn()} documents={[current, other]} />);
  expect(container.querySelectorAll("li.result-card")).toHaveLength(2);
  expect(exportedFiles([current, other])).toBe(2);
});
