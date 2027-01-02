// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import type {
  CaseSummary,
  ModelStatus,
  AssistanceUpdate, BackendInfo, CaseBackend, CaseDropEvent, CaseReview, CaseView, DeanonymizeResult, DocumentRecord, ImportProgress, ImportedDocument, MappingTarget, ModelPreferences, OcrPreviewPage, ReviewEdits,
} from "./types/workspace";

import namesContextual from "./test-names-status.json";

const info: BackendInfo = {
  mode: "native_experimental", local_only: true, real_document_processing: true,
  reveal_mock_file: false, copy_mock_file: false, copy_text: true,
};
const date = Date.parse("2026-11-29T18:00:00Z");
const first = { id: "a", name: "Dossier A", activeRevision: "aaaaaaaa0000", lastUsedAt: date };
const second = { id: "b", name: "Dossier B", activeRevision: "bbbbbbbb0000", lastUsedAt: date };
const selection = { caseId: first.id, generation: 1 };
const firstView: CaseView = { selection, case: first, mappingCount: 0, documents: [] };
const secondView: CaseView = { ...firstView, selection: { caseId: second.id, generation: 2 }, case: second };
const text = "📎 Éloïse\r\nValeur";
const draft: CaseReview = {
  token: "op-1", filename: "synthétique.txt", text, selection, revisionId: first.activeRevision,
  entities: [{ index: 0, start: 5, end: 13, category: "person", source: "model" }],
};
const published: DocumentRecord = {
  id: draft.token, error: null, revisionId: "cccccccc0000", state: "published",
  sourceName: draft.filename, destinationPath: "C:\\Sorties\\synthétique.anon.txt", processedAt: date,
  format: "txt", substitutions: 1,
};
let drop: (payload: CaseDropEvent) => void;
let progress: (payload: ImportProgress) => void;
const reviewResult = (review: CaseReview): ImportedDocument => ({ kind: "review", review });
const ocrResult = (page: OcrPreviewPage): ImportedDocument => ({ kind: "ocr", page });

function result(value: string): DeanonymizeResult {
  return { plain_text: value, segments: [{ text: value, is_restored: true, original_pseudonym: "Léo" }], restored_count: 1 };
}

function backend(): CaseBackend {
  return {
    initialize: vi.fn().mockResolvedValue({ cases: [first, second], issues: [] }),
    create: vi.fn().mockResolvedValue(secondView),
    open: vi.fn(async (id) => !id ? null : id === first.id ? firstView : secondView),
    rename: vi.fn(async (_, name) => ({ ...first, name })),
    delete: vi.fn().mockResolvedValue(undefined),
    history: vi.fn().mockResolvedValue(firstView),
    modelStatus: vi.fn().mockResolvedValue({ state: "idle", ocr: { state: "ready" } }),
    downloadModels: vi.fn().mockResolvedValue(undefined),
    importModelPack: vi.fn().mockResolvedValue(true),
    pickDocument: vi.fn().mockResolvedValue(reviewResult(draft)),
    cancelImport: vi.fn().mockResolvedValue(true),
    async onImportProgress(handler) { progress = handler; return () => {}; },
    review: vi.fn().mockResolvedValue(draft),
    approve: vi.fn().mockResolvedValue({ token: draft.token, filename: "synthétique.anon.txt", substitutions: 1, text: "📎 Léo" }),
    resumeReview: vi.fn().mockResolvedValue(undefined),
    cancel: vi.fn().mockResolvedValue(undefined),
    async onDrop(handler) { drop = handler; return () => {}; },
    exportFile: vi.fn().mockResolvedValue(published),
    verify: vi.fn().mockResolvedValue(undefined),
    reveal: vi.fn().mockResolvedValue(undefined),
    copyFile: vi.fn().mockResolvedValue(undefined),
    restore: vi.fn(async (_, value) => result(value)),
    copyText: vi.fn().mockResolvedValue(undefined),
  };
}

function button(name: string | RegExp) {
  return screen.getByRole<HTMLButtonElement>("button", { name });
}

// The case page holds the new document and the history; restoring is one step away.
function goTo(page: "dossier" | "restauration") {
  const target = screen.queryByRole("button", { name: page === "dossier" ? "Retour au dossier" : "Retrouver les vrais noms" });
  if (target) fireEvent.click(target);
}

function renderBackend(cases: CaseBackend) {
  render(<App connect={async () => ({ info, cases })} />);
}

async function openFirst(cases: CaseBackend) {
  renderBackend(cases);
  fireEvent.click(await screen.findByRole("button", { name: first.name }));
  await screen.findByRole("heading", { name: first.name });
}

async function openDecisions() {
  const tab = await screen.findByRole("button", { name: /^Décisions \(\d+\)$/ });
  fireEvent.click(tab);
}

async function approveByPicker() {
  fireEvent.click(button(/Choisir un document/));
  await screen.findByRole("main", { name: "Vérifier le document" });
  fireEvent.click(button("Aperçu avant export"));
  await screen.findByRole("heading", { name: "Aperçu avant export" });
}

beforeEach(() => {
  Object.defineProperties(HTMLDialogElement.prototype, {
    showModal: { configurable: true, value(this: HTMLDialogElement) { this.setAttribute("open", ""); } },
    close: { configurable: true, value(this: HTMLDialogElement) { this.removeAttribute("open"); } },
  });
});
afterEach(cleanup);

describe("persistent TXT desktop workspace", () => {
  it("reopens the protected history directly without importing or reprocessing", async () => {
    const service = backend();
    const recorded: CaseView = { ...firstView, documents: [
      { ...published, canEditMappings: true } as DocumentRecord,
      { ...published, id: "legacy" },
    ] };
    vi.mocked(service.open).mockResolvedValue(recorded);
    service.reopenMappings = vi.fn().mockResolvedValue({
      ...draft, token: "new-review",
      historicalEdits: { excluded: [0], added: [], separated: [], mapping: [], decisions: [] },
    } satisfies CaseReview);
    await openFirst(service);
    goTo("dossier");
    expect(screen.getByText(/Correction impossible : la revue de cette copie n’a pas été conservée/)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Modifier les mappings" }));
    await screen.findByRole("main", { name: "Vérifier le document" });
    expect(service.reopenMappings).toHaveBeenCalledWith(selection, published.id);
    expect(service.pickDocument).not.toHaveBeenCalled();
    expect(service.approve).not.toHaveBeenCalled();
  });

  it("lists, creates, renames, closes and reopens independent cases without loading the GLiNER engine", async () => {
    const service = backend();
    renderBackend(service);
    expect(await screen.findByRole("button", { name: first.name })).toBeTruthy();
    expect(button(second.name)).toBeTruthy();
    // The cases can render before the startup effect reads the model status.
    await waitFor(() => expect(service.modelStatus).toHaveBeenCalled());
    expect(service.open).not.toHaveBeenCalled();
    expect(service.downloadModels).not.toHaveBeenCalled();
    expect(service.pickDocument).not.toHaveBeenCalled();
    fireEvent.click(button("Nouveau dossier"));
    fireEvent.change(screen.getByLabelText("Nom du dossier"), { target: { value: "Dossier B" } });
    fireEvent.click(button("Créer le dossier"));
    await screen.findByRole("heading", { name: second.name });
    expect(service.create).toHaveBeenCalledWith(second.name);
    expect(button(first.name)).toBeTruthy();
    fireEvent.click(button(first.name));
    await screen.findByRole("heading", { name: first.name });
    fireEvent.click(button("Renommer"));
    fireEvent.change(screen.getByLabelText("Nom du dossier"), { target: { value: "Dossier renommé" } });
    fireEvent.click(button("Enregistrer le nom"));
    await screen.findByRole("heading", { name: "Dossier renommé" });
    expect(service.rename).toHaveBeenCalledWith(selection, "Dossier renommé");
    fireEvent.click(button("Fermer le dossier"));
    await screen.findByText("Sélectionnez un dossier ou créez-en un pour commencer.");
    expect(service.open).toHaveBeenLastCalledWith(null);
  });

  it("closes and clears the new-case form only after creation succeeds and selects its result", async () => {
    const service = backend();
    let finish!: (view: CaseView) => void;
    vi.mocked(service.create).mockRejectedValueOnce("case_name")
      .mockImplementationOnce(() => new Promise<CaseView>((resolve) => { finish = resolve; }));
    await openFirst(service);
    const newCase = { ...secondView, case: { ...second, id: "c", name: "Dossier C" }, selection: { caseId: "c", generation: 3 } };
    fireEvent.click(button("Nouveau dossier"));
    fireEvent.change(screen.getByLabelText("Nom du dossier"), { target: { value: "  Dossier C  " } });
    fireEvent.click(button("Créer le dossier"));
    await screen.findByRole("alert");
    expect((screen.getByLabelText("Nom du dossier") as HTMLInputElement).value).toBe("  Dossier C  ");
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
    fireEvent.click(button("Créer le dossier"));
    expect(button("Créer le dossier").disabled).toBe(true);
    expect(screen.getByLabelText("Nom du dossier")).toBeTruthy();
    await act(async () => finish(newCase));
    await screen.findByRole("heading", { name: "Dossier C" });
    expect(service.create).toHaveBeenLastCalledWith("Dossier C");
    expect(button("Dossier C").getAttribute("aria-current")).toBe("true");
    expect(screen.queryByLabelText("Nom du dossier")).toBeNull();
    expect(service.open).toHaveBeenCalledTimes(1);
    fireEvent.click(button("Nouveau dossier"));
    expect((screen.getByLabelText("Nom du dossier") as HTMLInputElement).value).toBe("");
  });

  it("accepts a multipage OCR document in one click without visiting any other page", async () => {
    const service = backend();
    service.approveOcrReview = vi.fn().mockResolvedValue(draft);
    service.ocrPreviewPage = vi.fn();
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({
      sessionId: 95, pageVersion: 1, page: 0, pageCount: 12, image: "AA==", coverage: "needs_review",
      notices: ["rotation_uncertain"], lines: [{ text: "Texte synthétique", bounds: [0, 0, 1, 1] }],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    expect(review.getByRole("tab", { name: "Comparaison", selected: true })).toBeTruthy();
    expect(review.queryByRole("checkbox")).toBeNull();
    expect(screen.queryByRole("button", { name: /Choisir un document/ })).toBeNull();
    fireEvent.click(review.getByRole("button", { name: "Pseudonymiser le document" }));
    await screen.findByRole("main", { name: "Vérifier le document" });
    expect(service.approveOcrReview).toHaveBeenCalledExactlyOnceWith(selection, 95, []);
    expect(service.ocrPreviewPage).not.toHaveBeenCalled();
  });

  it("locates a technical OCR blocker on a later page without losing edits", async () => {
    const service = backend();
    const page: OcrPreviewPage = {
      sessionId: 96, pageVersion: 1, page: 0, pageCount: 2, image: "AA==", coverage: "needs_review",
      lines: [{ text: "Texte synthétique", bounds: [0, 0, 1, 1] }],
    };
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult(page));
    service.approveOcrReview = vi.fn().mockRejectedValue({ ocr_page_blocked: { page: 1 } });
    service.ocrPreviewPage = vi.fn(async (_, index) => index === 1 ? ({
      ...page, page: 1, pageVersion: 2, coverage: "not_processed" as const, image: "", lines: [],
    }) : page);
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    const editor = () => review.getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" });
    fireEvent.change(editor(), { target: { value: "Texte corrigé" } });
    fireEvent.click(button("Pseudonymiser le document"));
    await screen.findByText(/Page 2 non transcrite/);
    await screen.findByText(/Page 2 sur 2/);
    expect(button("Pseudonymiser le document").disabled).toBe(true);
    fireEvent.click(button("Page précédente"));
    await screen.findByText(/Page 1 sur 2/);
    expect(editor().value).toBe("Texte corrigé");
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("sends only corrections to the existing entity review and preserves PDF export", async () => {
    const service = backend();
    const page: OcrPreviewPage = {
      sessionId: 7, pageVersion: 10, page: 0, pageCount: 2, image: "AA==", coverage: "needs_review",
      lines: [
        { text: "A1ice Exemple", bounds: [0.1, 0.1, 0.8, 0.2] },
        { text: "", bounds: [0.1, 0.3, 0.8, 0.4] },
      ],
      notices: ["unreadable_lines"],
      structure: {
        lines: [{ source: "native" }, { source: "ocr" }],
        coverage: "needsReview",
        notices: ["conflictingSources"],
      },
    };
    const next = {
      ...page, page: 1, pageVersion: 11, pageKind: "mixed", notices: ["unreadable_lines", "mixed_raster_only"],
      lines: [{ text: "Suite imprimée", bounds: [0, 0, 1, 1] }],
    } satisfies OcrPreviewPage;
    const correctedText = "Alice Exemple\nReste du texte";
    const ocrReview = {
      ...draft, filename: "scan-synthetique.pdf", format: "pdf", ocrReviewed: true,
      text: correctedText + "\nSuite imprimée", entities: [{ index: 0, start: 0, end: 13, category: "person", source: "model" }],
    } satisfies CaseReview;
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult(page));
    service.ocrPreviewPage = vi.fn(async (_, index) => index === 1 ? next : page);
    service.approveOcrReview = vi.fn().mockRejectedValueOnce("model_missing").mockResolvedValue(ocrReview);
    vi.mocked(service.approve).mockResolvedValue({ token: draft.token, filename: "scan-synthetique.anon.pdf", substitutions: 1, text: "Hélène Martin\nReste du texte" });
    vi.mocked(service.exportFile).mockResolvedValueOnce(null).mockResolvedValue({ ...published, destinationPath: "C:\\Sorties\\scan-synthetique.anon.pdf", format: "pdf" });
    await openFirst(service);
    const sidebar = screen.getByRole("complementary", { name: "Dossiers" });
    fireEvent.click(button(/Choisir un document/));
    const review = await screen.findByRole("region", { name: "Vérifier le texte du document" });
    expect(screen.getByRole("complementary", { name: "Dossiers" })).toBe(sidebar);
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
    expect(button(second.name).disabled).toBe(false);
    expect(button("Nouveau dossier").disabled).toBe(true);
    const editor = () => within(review).getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" });
    const proceed = () => within(review).getByRole<HTMLButtonElement>("button", { name: "Pseudonymiser le document" });
    expect(within(review).getByRole("img").getAttribute("alt")).toBe("Vue d’origine de la page 1");
    expect(editor().value).toBe("A1ice Exemple\n[PASSAGE ILLISIBLE NON TRANSCRIT]");
    expect(within(review).getByText(/le texte du PDF ne concordent pas partout/)).toBeTruthy();
    expect((within(review).getByText("Diagnostic de lecture").parentElement as HTMLDetailsElement).open).toBe(false);
    expect(within(review).getByText(/Des passages n’ont pas été lus/)).toBeTruthy();
    fireEvent.click(within(review).getByRole("button", { name: "Afficher les zones à vérifier (1)" }));
    expect(review.querySelectorAll(".ocr-image rect")).toHaveLength(1);
    expect(proceed().disabled).toBe(false);
    fireEvent.change(editor(), { target: { value: correctedText } });
    fireEvent.click(within(review).getByRole("tab", { name: "Détails et options" }));
    expect(within(review).queryByRole("textbox", { name: "Texte reconnu" })).toBeNull();
    fireEvent.click(within(review).getByRole("tab", { name: "Comparaison" }));
    expect(editor().value).toBe(correctedText);

    fireEvent.click(button("Page suivante"));
    await screen.findByText(/Page 2 sur 2/);
    expect(service.ocrPreviewPage).toHaveBeenLastCalledWith(selection, 1, undefined, page.sessionId);
    expect(editor().value).toBe("Suite imprimée\n[PASSAGE ILLISIBLE NON TRANSCRIT]");
    expect(within(review).getByText(/Des passages n’ont pas été lus/)).toBeTruthy();
    expect(within(review).getByText(/y compris le texte présent dans les images/)).toBeTruthy();
    fireEvent.click(button("Page précédente"));
    await screen.findByText(/Page 1 sur 2/);
    expect(editor().value).toBe(correctedText);
    fireEvent.change(editor(), { target: { value: correctedText + "." } });
    expect(proceed().disabled).toBe(false);
    fireEvent.change(editor(), { target: { value: correctedText } });
    fireEvent.click(proceed());
    await screen.findByText(/Modèle GLiNER ou moteur local manquant/);
    expect(editor().value).toBe(correctedText);
    await waitFor(() => expect(proceed().disabled).toBe(false));
    fireEvent.click(proceed());

    await screen.findByRole("main", { name: "Vérifier le document" });
    fireEvent.click(button("Afficher la page 1 du PDF"));
    expect(screen.getByRole("img", { name: "Vue d’origine de la page 1" }).getAttribute("src")).toBe("data:image/png;base64,AA==");
    fireEvent.click(button("Texte sélectionnable"));
    expect(screen.getByLabelText("Texte original du document")).toBeTruthy();
    expect(screen.getByRole("complementary", { name: "Dossiers" })).toBe(sidebar);
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
    expect(service.approveOcrReview).toHaveBeenLastCalledWith(selection, page.sessionId, [
      { page: 0, pageVersion: 10, text: correctedText, resolution: "transcribed" },
    ]);
    expect(service.pickDocument).toHaveBeenCalledOnce();
    expect(service.exportFile).not.toHaveBeenCalled();
    fireEvent.click(button("Aperçu avant export"));
    await screen.findByRole("button", { name: "Exporter en Markdown" });
    expect(screen.getByText("scan-synthetique.anon.md")).toBeTruthy();
    fireEvent.click(button("Exporter en Markdown"));
    await screen.findByText("Export annulé.");
    expect(service.exportFile).toHaveBeenLastCalledWith(selection, draft.token, "scan-synthetique.anon.md");
    expect(button("Exporter en Markdown").disabled).toBe(false);
    expect(screen.getByRole("complementary", { name: "Dossiers" })).toBe(sidebar);
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
    const format = screen.getByRole("combobox", { name: "Format d’export" });
    fireEvent.change(format, { target: { value: "txt" } });
    expect(screen.getByText("scan-synthetique.anon.txt")).toBeTruthy();
    fireEvent.change(format, { target: { value: "pdf" } });
    fireEvent.click(button("Exporter le PDF"));
    await screen.findByText("Fichier PDF exporté.");
    expect(screen.getByRole("complementary", { name: "Dossiers" })).toBe(sidebar);
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
    expect(service.exportFile).toHaveBeenCalledWith(selection, draft.token, "scan-synthetique.anon.pdf");

    vi.mocked(service.pickDocument).mockResolvedValue(null);
    await waitFor(() => expect(button("Nouveau document").disabled).toBe(false));
    fireEvent.click(button("Nouveau document"));
    await screen.findByText("Import annulé.");
    expect(service.pickDocument).toHaveBeenCalledTimes(2);
    expect(service.pickDocument).toHaveBeenLastCalledWith(selection);
    expect(button(/Choisir un document/)).toBeTruthy();
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
  });

  it("keeps M6 history and restoration separate from the OCR review", async () => {
    const service = backend();
    vi.mocked(service.open).mockResolvedValueOnce({ ...firstView, documents: [published] });
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({ sessionId: 2, pageVersion: 1, page: 0, pageCount: 1, image: "AA==", lines: [] }));
    service.closeOcrPreview = vi.fn().mockResolvedValue(undefined);
    await openFirst(service);

    goTo("restauration");
    const restore = screen.getByRole("region", { name: "Retrouver les vrais noms" });
    fireEvent.change(within(restore).getByRole("textbox", { name: "Réponse IA" }), { target: { value: "Brouillon M6" } });
    goTo("dossier");
    fireEvent.click(button(/Choisir un document/));
    await screen.findByRole("region", { name: "Vérifier le texte du document" });
    // Neither the history, the restoration nor the settings can be reached meanwhile.
    expect(screen.queryByRole("button", { name: "Retrouver les vrais noms" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "Documents prêts" })).toBeNull();
    expect(button("Réglages").disabled).toBe(true);
    expect(service.exportFile).not.toHaveBeenCalled();

    fireEvent.click(button("Fermer la vérification"));
    await waitFor(() => expect(button("Réglages").disabled).toBe(false));
    goTo("dossier");
    expect(screen.getByText(published.sourceName)).toBeTruthy();
    goTo("restauration");
    expect(within(restore).getByRole<HTMLTextAreaElement>("textbox", { name: "Réponse IA" }).value).toBe("Brouillon M6");
    expect(service.closeOcrPreview).toHaveBeenCalledWith(selection, 2);
  });

  it("requires a confirmed case switch during OCR and retains corrections if the native close fails", async () => {
    const service = backend();
    service.approveOcrReview = vi.fn().mockResolvedValue(draft);
    service.closeOcrPreview = vi.fn().mockRejectedValueOnce("busy").mockResolvedValue(undefined);
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({
      page: 0, pageCount: 1, sessionId: 23, pageVersion: 1, image: "AA==", lines: [],
    }));
    await openFirst(service);
    const sidebar = screen.getByRole("complementary", { name: "Dossiers" });
    fireEvent.click(button(/Choisir un document/));
    const review = await screen.findByRole("region", { name: "Vérifier le texte du document" });
    const editor = within(review).getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" });
    fireEvent.change(editor, { target: { value: "Texte corrigé, à ne pas perdre" } });

    fireEvent.click(button(second.name));
    let dialog = await screen.findByRole("dialog", { name: "Changer de dossier ?" });
    expect(dialog.textContent).toContain(second.name);
    expect(service.open).toHaveBeenCalledTimes(1);
    fireEvent.click(within(dialog).getByRole("button", { name: "Continuer ici" }));
    expect(editor.value).toBe("Texte corrigé, à ne pas perdre");
    expect(service.closeOcrPreview).not.toHaveBeenCalled();
    expect(button(first.name).getAttribute("aria-current")).toBe("true");

    fireEvent.click(button(second.name));
    dialog = await screen.findByRole("dialog", { name: "Changer de dossier ?" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Abandonner et changer" }));
    expect(await within(dialog).findByRole("alert")).toBeTruthy();
    expect(editor.value).toBe("Texte corrigé, à ne pas perdre");
    expect(service.open).toHaveBeenCalledTimes(1);

    fireEvent.click(within(dialog).getByRole("button", { name: "Abandonner et changer" }));
    await screen.findByRole("heading", { name: second.name });
    expect(screen.queryByRole("region", { name: "Vérifier le texte du document" })).toBeNull();
    expect(service.closeOcrPreview).toHaveBeenLastCalledWith(selection, 23);
    expect(service.open).toHaveBeenLastCalledWith(second.id);
    expect(screen.getByRole("complementary", { name: "Dossiers" })).toBe(sidebar);
    expect(button(second.name).getAttribute("aria-current")).toBe("true");
  });

  it("keeps the active case visible through entity review and cancels that review before switching", async () => {
    const service = backend();
    await openFirst(service);
    const sidebar = screen.getByRole("complementary", { name: "Dossiers" });
    fireEvent.click(button(/Choisir un document/));
    await screen.findByRole("main", { name: "Vérifier le document" });
    expect(screen.getByRole("complementary", { name: "Dossiers" })).toBe(sidebar);
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
    expect(button("Supprimer Dossier B").disabled).toBe(true);

    fireEvent.click(button(second.name));
    const dialog = await screen.findByRole("dialog", { name: "Changer de dossier ?" });
    expect(service.cancel).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByRole("button", { name: "Abandonner et changer" }));
    await screen.findByRole("heading", { name: second.name });
    expect(service.cancel).toHaveBeenCalledWith(selection, draft.token);
    expect(vi.mocked(service.cancel).mock.invocationCallOrder[0]).toBeLessThan(vi.mocked(service.open).mock.invocationCallOrder[1]);
    expect(button(second.name).getAttribute("aria-current")).toBe("true");
  });

  it("supports manual turn and explicit automatic re-read, resetting only that page's review", async () => {
    const service = backend();
    const page: OcrPreviewPage = {
      sessionId: 3, pageVersion: 1, page: 0, pageCount: 1, image: "AA==", pageKind: "mixed", coverage: "needs_review",
      orientation: { applied: 0, status: "uncertain" },
      notices: ["rotation_uncertain", "unreadable_lines"],
      lines: [
        { text: "Titre d’origine", bounds: [0.1, 0.1, 0.8, 0.2] },
        { text: "Texte simulé", bounds: [0.1, 0.2, 0.8, 0.3] },
      ],
      structure: { lines: [{ source: "native" }, { source: "ocr" }], layout: "tableCandidate" },
    };
    let version = page.pageVersion;
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult(page));
    service.approveOcrReview = vi.fn().mockResolvedValue(draft);
    service.ocrPreviewPage = vi.fn<NonNullable<CaseBackend["ocrPreviewPage"]>>(async (_, __, rotation) => ({
      ...page, pageVersion: ++version, orientation: rotation === undefined
        ? { applied: 90, status: "automatic" } : { applied: rotation, status: "manual" },
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = await screen.findByRole("region", { name: "Vérifier le texte du document" });
    expect(within(review).getByText(/Vérifiez le sens de lecture/)).toBeTruthy();
    expect(within(review).getByText(/ordre des colonnes/)).toBeTruthy();
    const editor = within(review).getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" });
    expect(editor.value).toBe("Titre d’origine\nTexte simulé\n[PASSAGE ILLISIBLE NON TRANSCRIT]");
    fireEvent.change(editor, { target: { value: "Correction" } });
    fireEvent.click(within(review).getByRole("tab", { name: "Détails et options" }));
    const turn = within(review).getByText("Tourner la page");
    fireEvent.click(turn);
    const rotation = within(review).getByRole<HTMLSelectElement>("combobox", { name: "Rotation de lecture" });
    expect(Array.from(rotation.options, (option) => option.value)).toEqual(["auto", "0", "90", "180", "270"]);
    fireEvent.change(rotation, { target: { value: "270" } });
    fireEvent.click(button("Relancer la lecture"));
    expect(service.ocrPreviewPage).not.toHaveBeenCalled();
    fireEvent.click(button("Relire et perdre les corrections de cette page"));
    await waitFor(() => expect(editor.value).toBe("Titre d’origine\nTexte simulé\n[PASSAGE ILLISIBLE NON TRANSCRIT]"));
    expect(service.ocrPreviewPage).toHaveBeenLastCalledWith(selection, 0, 270, 3, false);
    expect(review.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AA==");

    fireEvent.change(rotation, { target: { value: "auto" } });
    fireEvent.click(button("Relancer la lecture"));
    await waitFor(() => expect(service.ocrPreviewPage).toHaveBeenLastCalledWith(selection, 0, undefined, 3, true));
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("shows a proposed table without changing the editable projection and hides it after edits", async () => {
    const service = backend();
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({
      sessionId: 5, pageVersion: 1, page: 0, pageCount: 1, image: "AA==", coverage: "needs_review",
      lines: [
        { text: "Ligne A", bounds: [0.1, 0.1, 0.3, 0.2] },
        { text: "74,54", bounds: [0.6, 0.1, 0.8, 0.2] },
        { text: "Hors tableau", bounds: [0.1, 0.8, 0.8, 0.9] },
      ],
      tableHints: [{ method: "slanet", rows: [], cells: [["Ligne A", "74,54", null]], spans: [[[1, 2], [1, 1], [1, 1]]] }],
      tableReview: { status: "reconstructed", attempts: 2, rows: 1, columns: 4, assigned: 2, native: 1, rechecks: 1, guided: true, cellReads: 3,
        details: [
          { region: "fullPage", sourcePixels: [1240, 1700], fittedPixels: [356, 488], paddedPixels: [488, 488],
            predictedCells: 14, predictedSpans: 2, usableBoxes: 10, reason: "incompleteRows" },
          { region: "predictedTable", sourcePixels: [1130, 700], fittedPixels: [488, 302], paddedPixels: [488, 488],
            predictedCells: 3, predictedSpans: 1, usableBoxes: 2, reason: null },
        ] },
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    const editor = review.getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" });
    fireEvent.click(review.getByRole("tab", { name: "Détails et options" }));
    review.getByText("Aperçu du tableau").closest("details")!.open = true;
    const grid = review.getByRole("table", { name: "Proposition de structure du tableau" });
    expect(within(grid).getAllByRole("cell").map((cell) => cell.textContent)).toEqual(["Ligne A", "74,54", "Non renseignée"]);
    review.getByText("Diagnostic de lecture").closest("details")!.open = true;
    expect(review.getByText(/1 × 4.*2 cellules renseignées.*1 avec texte natif/)).toBeTruthy();
    expect(review.getByText("Guidée par les cellules")).toBeTruthy();
    expect(review.getByText("Lectures OCR dans les cellules").nextElementSibling?.textContent).toBe("3");
    expect(within(grid).getAllByRole("cell")[0].getAttribute("colspan")).toBe("2");
    expect(review.getByText(/1240 × 1700 px avant traitement.*14 cellules prédites.*rangées de largeurs incompatibles/)).toBeTruthy();
    expect(review.getByText(/Essai 2 : recadrage du tableau proposé/)).toBeTruthy();
    expect(review.getByText(/1130 × 700 px avant traitement.*3 cellules prédites.*grille retenue/)).toBeTruthy();
    expect(editor.value).toBe("Ligne A\n74,54\nHors tableau");
    fireEvent.change(editor, { target: { value: "Texte corrigé" } });
    expect(review.queryByText("Aperçu du tableau")).toBeNull();
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("explains rejected Table Transformer proposals without replacing the approved text", async () => {
    const service = backend();
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({
      sessionId: 5, pageVersion: 1, page: 0, pageCount: 1, image: "AA==", coverage: "needs_review",
      lines: [{ text: "Projection originale", bounds: [0.1, 0.1, 0.8, 0.2] }],
      tableHints: [{ method: "tatrCandidate", rows: [], cells: [["Lecture locale"]], spans: [[[1, 1]]] }],
      tatr: { status: "reviewOnly", detected: 1, proposals: 1, corroborated: 0,
        issues: ["textCrossesCells", "unverifiedBorders"], previewOcrCells: 1 },
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    expect(review.getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" }).value).toBe("Projection originale");
    fireEvent.click(review.getByRole("tab", { name: "Détails et options" }));
    review.getByText("Diagnostic de lecture").closest("details")!.open = true;
    review.getByText("Aperçu du tableau").closest("details")!.open = true;
    expect(review.getByText("Des lignes de texte traversent plusieurs cellules.")).toBeTruthy();
    expect(review.getByText("Certaines bordures détectées ne concordent pas avec l’image.")).toBeTruthy();
    expect(review.getByText(/1 cellule.*relue.*aperçu uniquement/)).toBeTruthy();
    expect(review.getByText(/Elle n’est pas utilisée pour l’export/)).toBeTruthy();
  });

  it("renders three disjoint table previews without changing the transcript", async () => {
    const service = backend();
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({
      sessionId: 5, pageVersion: 1, page: 0, pageCount: 1, image: "AA==", coverage: "needs_review",
      lines: [
        { text: "Alpha", bounds: [0.1, 0.1, 0.2, 0.2] },
        { text: "Bêta", bounds: [0.4, 0.1, 0.5, 0.2] },
        { text: "Gamma", bounds: [0.7, 0.1, 0.8, 0.2] },
      ],
      tableHints: [0, 1, 2].map((line) => ({ method: "vector", rows: [[line]] })),
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    expect(review.getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" }).value).toBe("Alpha\nBêta\nGamma");
    fireEvent.click(review.getByRole("tab", { name: "Détails et options" }));
    for (const [i, expected] of ["Alpha", "Bêta", "Gamma"].entries()) {
      review.getByText(`Aperçu du tableau ${i+1}`).closest("details")!.open = true;
      const table = review.getByRole("table", { name: `Proposition de structure du tableau ${i+1}` });
      expect(within(table).getByRole("cell").textContent).toBe(expected);
    }
  });

  it("inserts a handwritten marker where explicitly selected without removing neighbouring print", async () => {
    const service = backend();
    service.approveOcrReview = vi.fn().mockResolvedValue(draft);
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({
      sessionId: 4, pageVersion: 1, page: 0, pageCount: 1, image: "AA==", pageKind: "mixed", coverage: "needs_review",
      lines: [
        { text: "Imprimé intact", bounds: [0.1, 0.1, 0.8, 0.2] },
        { text: "Lecture douteuse", bounds: [0.1, 0.5, 0.8, 0.6] },
        { text: "", bounds: [0.1, 0.7, 0.8, 0.8] },
      ],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    const editor = review.getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" });
    editor.setSelectionRange("Imprimé intact\n".length, "Imprimé intact\nLecture douteuse".length);
    fireEvent.click(review.getByRole("tab", { name: "Détails et options" }));
    fireEvent.click(review.getByRole("button", { name: "Signaler un passage manuscrit non transcrit" }));
    expect(editor.value).toBe("Imprimé intact\n[ZONE MANUSCRITE NON TRANSCRITE]\n[PASSAGE ILLISIBLE NON TRANSCRIT]");
    expect(service.approveOcrReview).not.toHaveBeenCalled();
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it.each([
    ["ocr_detection_budget", /pendant la détection des zones de texte/],
    ["ocr_recognition_budget", /pendant la reconnaissance des lignes/],
  ])("shows %s instead of treating an OCR failure as an empty page", async (notice, detail) => {
    const service = backend();
    service.approveOcrReview = vi.fn().mockResolvedValue(draft);
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({
      sessionId: 6, pageVersion: 1, page: 0, pageCount: 1, pageKind: "scanned",
      image: "AA==", lines: [], coverage: "not_processed", notices: [notice],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    expect(review.getByText(/La lecture automatique a atteint sa limite/)).toBeTruthy();
    expect(review.queryByText(/Aucun texte exploitable/)).toBeNull();
    expect(button("Pseudonymiser le document").disabled).toBe(true);
    fireEvent.click(review.getByRole("tab", { name: "Détails et options" }));
    fireEvent.click(review.getByText("Diagnostic de lecture"));
    expect(review.getByText(detail)).toBeTruthy();
  });

  it("requires an explicit transcription when only part of the page was read", async () => {
    const service = backend();
    service.approveOcrReview = vi.fn().mockResolvedValue(draft);
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult({
      sessionId: 6, pageVersion: 1, page: 0, pageCount: 1, pageKind: "mixed",
      image: "AA==", lines: [{ text: "Texte natif", bounds: [0, 0, 1, 0.3] }],
      coverage: "needs_review", notices: ["ocr_execution_failed", "ocr_partial_result"],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    expect(review.getByText(/La lecture automatique a échoué/)).toBeTruthy();
    expect(review.getByText(/ne couvre qu’une partie de la page/)).toBeTruthy();
    expect(button("Pseudonymiser le document").disabled).toBe(true);
    fireEvent.change(review.getByRole("textbox", { name: "Texte reconnu" }), {
      target: { value: "Texte natif\nTranscription vérifiée" },
    });
    fireEvent.click(button("Pseudonymiser le document"));
    await screen.findByRole("main", { name: "Vérifier le document" });
    expect(service.approveOcrReview).toHaveBeenCalledWith(selection, 6, [
      { page: 0, pageVersion: 1, text: "Texte natif\nTranscription vérifiée", resolution: "transcribed" },
    ]);
  });

  it("requires a deliberate omission when the original cannot be displayed", async () => {
    const service = backend();
    const page: OcrPreviewPage = {
      sessionId: 6, pageVersion: 1, page: 0, pageCount: 2, image: "", lines: [], pageKind: "indeterminate", coverage: "not_processed",
      notices: ["render_unavailable", "unknown_future_notice"],
    };
    service.approveOcrReview = vi.fn().mockResolvedValue(draft);
    vi.mocked(service.pickDocument).mockResolvedValue(ocrResult(page));
    service.ocrPreviewPage = vi.fn().mockResolvedValue({
      ...page, page: 1, pageVersion: 2, pageKind: "native", coverage: "needs_review", notices: [],
      image: "AA==", lines: [{ text: "Texte natif exemple", bounds: [0, 0, 1, 1] }],
    });
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = await screen.findByRole("region", { name: "Vérifier le texte du document" });
    expect(within(review).getByText(/L’original ne peut pas être affiché/)).toBeTruthy();
    expect(within(review).queryByRole("img")).toBeNull();
    expect(within(review).queryByRole("checkbox")).toBeNull();
    expect(button("Pseudonymiser le document").disabled).toBe(true);
    fireEvent.click(within(review).getByRole("tab", { name: "Détails et options" }));
    fireEvent.click(within(review).getByText("Laisser cette page de côté"));
    fireEvent.click(button("Omettre cette page du résultat"));
    expect(within(review).queryByText(/Page laissée de côté/)).toBeNull();
    fireEvent.click(button("Confirmer l’omission de cette page"));
    expect(within(review).getByText(/Page laissée de côté/)).toBeTruthy();
    expect(button("Pseudonymiser le document").disabled).toBe(false);
    fireEvent.click(button("Page suivante"));
    await screen.findByText(/Page 2 sur 2/);
    fireEvent.click(button("Pseudonymiser le document"));
    await screen.findByRole("main", { name: "Vérifier le document" });
    expect(service.approveOcrReview).toHaveBeenCalledWith(selection, 6, [
      { page: 0, pageVersion: 1, text: "", resolution: "omitted" },
    ]);
  });

  it("keeps the single document entry available when OCR files are missing", async () => {
    const service = backend();
    vi.mocked(service.modelStatus).mockResolvedValue({
      state: "idle", ocr: { state: "failed", error: "ocr_model_download" },
    });
    await openFirst(service);
    expect(button(/Choisir un document/).disabled).toBe(false);
    fireEvent.click(button(/Choisir un document/));
    expect(await screen.findByRole("main", { name: "Vérifier le document" })).toBeTruthy();
    expect(service.downloadModels).not.toHaveBeenCalled();
  });

  it("routes a scanned PDF drop to the same verified-text review without exporting it", async () => {
    const service = backend();
    await openFirst(service);
    act(() => drop({ status: "started", selection }));
    act(() => drop({ status: "finished", selection, result: { Ok: ocrResult({
      sessionId: 9, pageVersion: 1, page: 0, pageCount: 1, image: "AA==", lines: [],
    }) } }));
    expect(await screen.findByRole("region", { name: "Vérifier le texte du document" })).toBeTruthy();
    expect(service.pickDocument).not.toHaveBeenCalled();
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("shows import progress and safely cancels without opening a stale review", async () => {
    const service = backend();
    let fail!: (error: unknown) => void;
    vi.mocked(service.pickDocument).mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    act(() => progress({ selection, importId: 7, stage: "ocr" }));
    const cancel = await screen.findByRole("button", { name: "Annuler" });
    fireEvent.click(cancel);
    await waitFor(() => expect(service.cancelImport).toHaveBeenCalledWith(selection, 7));
    act(() => fail("import_cancelled"));
    expect(await screen.findByText("Import annulé.")).toBeTruthy();
    expect(service.review).not.toHaveBeenCalled();
    expect(screen.queryByRole("main", { name: "Vérifier le document" })).toBeNull();
  });

  it("reports DPAPI failure, prevents work and retries opening storage", async () => {
    const service = backend();
    vi.mocked(service.initialize).mockRejectedValueOnce("protection_unavailable");
    renderBackend(service);
    expect((await screen.findByRole("alert")).textContent).toContain("DPAPI");
    expect(button("Nouveau dossier").disabled).toBe(true);
    expect(service.modelStatus).not.toHaveBeenCalled();
    fireEvent.click(button("Réessayer l’ouverture des dossiers"));
    await screen.findByRole("button", { name: first.name });
    expect(service.initialize).toHaveBeenLastCalledWith(true);
  });

  it("keeps cases usable with missing models and downloads only upon explicit model selection", async () => {
    const service = backend();
    vi.mocked(service.modelStatus).mockResolvedValue({
      state: "failed", error: "model_missing", ocr: { state: "loading" },
    });
    renderBackend(service);
    expect(await screen.findByRole("button", { name: "Gérer les modèles locaux" })).toBeTruthy();
    expect(service.downloadModels).not.toHaveBeenCalled();
    expect(button(second.name).disabled).toBe(false);
    fireEvent.click(button(first.name));
    await screen.findByRole("heading", { name: first.name });
    expect(button(/Choisir un document/).disabled).toBe(false);
    fireEvent.click(button("Gérer les modèles locaux"));
    fireEvent.click(button("Télécharger GLiNER"));
    await waitFor(() => expect(service.downloadModels).toHaveBeenCalledWith("gliner"));
    expect(service.pickDocument).not.toHaveBeenCalled();
    fireEvent.click(button("Importer GLiNER"));
    await waitFor(() => expect(service.importModelPack).toHaveBeenCalledWith("gliner"));
  });

  it("reviews a native TXT drop, including manual UTF-8 edits, before export or clipboard actions", async () => {
    const service = backend();
    vi.mocked(service.history).mockResolvedValue({ ...firstView, documents: [published], case: { ...first, activeRevision: published.revisionId } });
    await openFirst(service);
    act(() => drop({ status: "started", selection }));
    expect(button(second.name).disabled).toBe(true);
    act(() => drop({ status: "finished", selection, result: { Ok: reviewResult(draft) } }));
    const review = await screen.findByRole("main", { name: "Vérifier le document" });
    expect(button(second.name).disabled).toBe(false);
    let preview = within(review).getByLabelText("Texte original du document");
    expect(preview.textContent).toBe(text);
    expect(preview.querySelector("mark")?.textContent).toBe("Éloïse");
    expect(service.exportFile).not.toHaveBeenCalled();
    const map = within(screen.getByRole("region", { name: "Carte des identités" }));
    expect(map.getByText("Substitutions à l’export")).toBeTruthy();
    fireEvent.click(map.getByRole("button", { name: "Écarter le faux positif : Éloïse" }));
    expect(button("Aperçu avant export").disabled).toBe(true);
    preview = within(review).getByLabelText("Texte original du document");
    const range = document.createRange();
    const node = preview.lastChild!;
    range.setStart(node, node.textContent!.indexOf("Valeur"));
    range.setEnd(node, node.textContent!.length);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.mouseUp(preview);
    fireEvent.click(button("Ajouter cette mention"));
    fireEvent.click(button("Aperçu avant export"));
    await screen.findByRole("heading", { name: "Aperçu avant export" });
    expect(service.approve).toHaveBeenCalledWith(selection, draft.token, {
      excluded: [0], added: [{ start: 15, end: 21, category: "person" }],
      mapping: [{ span: { start: 15, end: 21 }, target: { kind: "new", anchor: { start: 15, end: 21 } } }],
    });
    expect(screen.queryByRole("button", { name: "Copier le fichier" })).toBeNull();
    fireEvent.click(button("Exporter le TXT"));
    await screen.findByText("Fichier TXT exporté.");
    expect(service.exportFile).toHaveBeenCalledWith(selection, draft.token, "synthétique.anon.txt");
    fireEvent.click(button("Copier le fichier"));
    await screen.findByText("Fichier TXT copié dans le presse-papiers.");
    expect(service.copyFile).toHaveBeenCalledWith(selection, published.id);
    goTo("restauration");
    fireEvent.change(screen.getByRole("textbox", { name: "Réponse IA" }), { target: { value: "Léo" } });
    await within(screen.getByRole("region", { name: "Texte restauré" })).findByText("Léo");
    fireEvent.click(button("Copier le résultat"));
    await screen.findByText("Résultat copié.");
    expect(service.copyText).toHaveBeenCalledWith(selection, "Léo");
  });

  it("offers to correct a names copy right after saving it", async () => {
    const service = backend();
    const saved = { ...published, canEditMappings: true, namesReview: true } as DocumentRecord;
    vi.mocked(service.exportFile).mockResolvedValue(saved);
    service.reopenMappings = vi.fn().mockRejectedValueOnce("source_changed")
      .mockResolvedValue({ ...draft, token: "again" } satisfies CaseReview);
    await openFirst(service);
    await approveByPicker();
    fireEvent.click(button("Exporter le TXT"));
    await screen.findByText("Fichier TXT exporté.");
    fireEvent.click(button("Corriger"));
    await screen.findByText(/Le document d’origine a été modifié, déplacé ou supprimé/);
    expect(service.reopenMappings).toHaveBeenCalledWith(selection, saved.id);
    expect(screen.queryByRole("main", { name: "Vérifier le document" })).toBeNull();
  });

  it("automatically advances through every identifier explicitly flagged for review", async () => {
    const service = backend();
    const prefix = "Contact : Éloïse\r\nIBAN : ";
    const value = "FR00 2004 1010 0505";
    const tail = "\r\nCarte : 5555 5555 5555 4445";
    const start = "Contact : ".length;
    const ibanStart = new TextEncoder().encode(prefix).length;
    const cardStart = ibanStart + value.length + "\r\nCarte : ".length;
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text: prefix + value + tail,
      entities: [{ index: 0, start, end: start + 7, category: "person", source: "model" }],
      identifierReviews: [
        { start: ibanStart, end: ibanStart + value.length, category: "iban", reason: "identifier", candidates: [] },
        { start: cardStart, end: cardStart + "5555 5555 5555 4445".length, category: "credit_card", reason: "identifier", candidates: [] },
      ],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await openDecisions();
    await screen.findByRole("heading", { name: "Faut-il masquer ce passage ?" });
    const approve = button("Aperçu avant export");
    expect(approve.disabled).toBe(false);
    const direct = button("Exporter le TXT");
    expect(direct.disabled).toBe(true);
    expect(screen.getByText("Ce texte sera visible tel quel dans le fichier exporté.")).toBeTruthy();
    fireEvent.click(button("Conserver en clair"));
    expect(approve.disabled).toBe(false);
    expect(service.approve).not.toHaveBeenCalled();
    expect(screen.getByText("1 décision restante")).toBeTruthy();
    expect(within(screen.getByRole("region", { name: "Faut-il masquer ce passage ?" })).getByText("5555 5555 5555 4445", { selector: "mark" })).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole("heading", { name: "Faut-il masquer ce passage ?" }));
    fireEvent.click(button("Remplacer cette valeur"));
    expect(document.activeElement).toBe(button("Exporter le TXT"));
    expect(approve.disabled).toBe(false);
    fireEvent.click(direct);
    await screen.findByText("Fichier TXT exporté.");
    expect(service.approve).toHaveBeenCalledWith(selection, draft.token, {
      excluded: [], added: [], decisions: [{ action: "keep" }, { action: "substitute" }],
    });
  });

  it("opens Markdown export in one review click, but only after native approval", async () => {
    const service = backend();
    const ocrDraft = { ...draft, format: "pdf" as const, filename: "Contrat.pdf", ocrReviewed: true };
    const approved = { token: draft.token, filename: "Contrat.anon.pdf", substitutions: 1, text: "📎 Léo" };
    let finish!: () => void;
    vi.mocked(service.approve).mockImplementationOnce(() => new Promise((resolve) => {
      finish = () => resolve(approved);
    }));
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult(ocrDraft));
    vi.mocked(service.exportFile).mockResolvedValueOnce(null).mockResolvedValueOnce({ ...published, outputFormat: "md" });
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const direct = await screen.findByRole<HTMLButtonElement>("button", { name: "Exporter en Markdown" });
    expect(screen.getByText("0 décisions restantes")).toBeTruthy();
    fireEvent.click(direct);
    expect(screen.getByText("Vérification en cours…")).toBeTruthy();
    expect(service.approve).toHaveBeenCalledWith(selection, draft.token, { added: [], excluded: [] });
    expect(service.exportFile).not.toHaveBeenCalled();
    await act(async () => finish());
    await screen.findByText("Export annulé.");
    expect(service.exportFile).toHaveBeenCalledExactlyOnceWith(selection, draft.token, "Contrat.anon.md");
    expect(screen.getByRole("heading", { name: "Prêt à exporter" })).toBeTruthy();
    expect(screen.getByLabelText("Texte pseudonymisé").closest("details")?.open).toBe(false);
    fireEvent.click(button("Exporter en Markdown"));
    await screen.findByText("Fichier Markdown exporté.");
    expect(service.approve).toHaveBeenCalledTimes(1);
  });

  it("needs one click per identity decision, then one to export; conflicts still prevent the save", async () => {
    const service = backend();
    const names = "Petit ; Durand";
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text: names, entities: [],
      identifierReviews: [
        { start: 0, end: 5, category: "person", reason: "identity_conflict", candidates: [
          { id: 1, original: "Anne Petit", pseudonym: "Léna Valin", saved: true, compatible: true },
        ] },
        { start: 8, end: 14, category: "person", reason: "identity_conflict", candidates: [
          { id: 2, original: "Paul Durand", pseudonym: "Théo Valin", saved: false, compatible: true },
        ] },
      ],
    }));
    vi.mocked(service.approve).mockResolvedValueOnce({ conflict: { start: 8, end: 14 }, issue: "identity" });
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await openDecisions();
    const choose = await screen.findByRole("button", { name: /Associer à Anne Petit/ });
    expect(screen.getByText("2 décisions restantes")).toBeTruthy();
    expect(button("Exporter le TXT").disabled).toBe(true);
    fireEvent.click(choose);
    expect(screen.getByText("1 décision restante")).toBeTruthy();
    expect(button("Exporter le TXT").disabled).toBe(true);
    fireEvent.click(button(/Associer à Paul Durand/));
    expect(screen.getByText("0 décisions restantes")).toBeTruthy();
    expect(screen.getByText("Toutes les décisions sont prises.")).toBeTruthy();
    const direct = button("Exporter le TXT");
    expect(document.activeElement).toBe(direct);
    fireEvent.click(direct);
    await screen.findByRole("alert");
    expect(service.exportFile).not.toHaveBeenCalled();
    expect(button("Exporter le TXT").disabled).toBe(true);
    expect(service.approve).toHaveBeenCalledExactlyOnceWith(selection, draft.token, {
      added: [], excluded: [], decisions: [{ action: "link", candidate: 0 }, { action: "link", candidate: 0 }],
    });
    fireEvent.click(button("Aller à un passage"));
    fireEvent.click(button(/Associer à Paul Durand/));
    fireEvent.click(button("Exporter le TXT"));
    await screen.findByText("Fichier TXT exporté.");
  });

  it("allows a checked preview without a manual identity choice and shows neutral masks", async () => {
    const service = backend();
    vi.mocked(service.approve).mockResolvedValueOnce({
      token: draft.token, filename: "synthétique.anon.txt", substitutions: 1,
      text: "[IDENTITE_A_VERIFIER_0123456789abcdef]", automaticMasks: 1,
    });
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text: "Rochedor", entities: [],
      identifierReviews: [{ start: 0, end: 8, category: "person", reason: "ambiguous_identity", candidates: [] }],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const preview = await screen.findByRole<HTMLButtonElement>("button", { name: "Aperçu avant export" });
    expect(preview.disabled).toBe(false);
    fireEvent.click(preview);
    await screen.findByText("1 mention masquée sans rattachement certain.");
    expect(service.approve).toHaveBeenCalledWith(selection, draft.token, {
      excluded: [], added: [], decisions: [{ action: "automatic" }],
    });
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("applies one explicit decision to grouped review entries across display formats", async () => {
    const service = backend();
    // Force a manual payload to exercise grouping in the UI, not the native
    // policy that can automatically classify a complete structured value.
    const values = ["FR00 0000 0000 0000 0000 0000 000", "FR00 00000 00000 00000000000 00"];
    const text = values.join("\n");
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text, entities: [],
      identifierReviews: values.map((value) => ({
        start: text.indexOf(value), end: text.indexOf(value) + value.length,
        category: "iban", reason: "identifier", candidates: [],
      })),
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await openDecisions();
    await screen.findByText("Ce choix s’applique aux 2 occurrences de cet identifiant.");
    const approve = button("Aperçu avant export");
    expect(approve.disabled).toBe(false);
    fireEvent.click(button("Remplacer cette valeur"));
    expect(approve.disabled).toBe(false);
    fireEvent.click(approve);
    expect(service.approve).toHaveBeenCalledWith(selection, draft.token, {
      excluded: [], added: [], decisions: [{ action: "substitute" }, { action: "substitute" }],
    });
  });

  it("shows guarded structured replacements as active without confirming them individually", async () => {
    const service = backend();
    const text = "Adresse : rue du Test";
    const span = { start: 10, end: text.length, category: "address" as const };
    const exact = "avenue des Lilas";
    service.prepareReview = vi.fn(async (_selection, _token, edits) => ({
      prepared: { stamp: "stamp", replacements: edits.excluded.length ? [] : [{ ...span, replacement: exact }] },
    }));
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text, entities: [{ index: 0, ...span, source: "rule", pseudonym: "ancienne proposition" }],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
    const address = await map.findByText(exact);
    expect(address.closest("[data-export-state]")?.getAttribute("data-export-state")).toBe("active");
    expect(screen.getByText("1 substitution active")).toBeTruthy();
    expect(screen.getByText("Aucune décision à prendre.")).toBeTruthy();
    expect(map.queryByText("ancienne proposition")).toBeNull();
    expect(screen.queryByText("Substitutions automatiques")).toBeNull();
    expect(button("Aperçu avant export").disabled).toBe(false);
    fireEvent.click(map.getByRole("button", { name: /^Écarter le faux positif : rue/ }));
    expect(button("Aperçu avant export").disabled).toBe(true);
    fireEvent.change(map.getByLabelText("Filtrer"), { target: { value: "excluded" } });
    expect(map.getByText("Reste en clair").closest(".identity-map-group")?.querySelector(".identity-map-connector svg")).toBeNull();
    fireEvent.click(map.getByRole("button", { name: /^Réintégrer : rue/ }));
    await waitFor(() => expect(button("Aperçu avant export").disabled).toBe(false));
  });

  it("post-54: groups prepared automatic names and keeps the homonym decision separate", async () => {
    const service = backend();
    const text = "Alix Derval; Mme Alix Derval; Mikael Derval; Derval";
    const person = (value: string, last = false) => {
      const start = last ? text.lastIndexOf(value) : text.indexOf(value);
      return { start, end: start + value.length, category: "person" as const };
    };
    const a = person("Alix Derval");
    const b = person("Mme Alix Derval");
    const c = person("Mikael Derval");
    const pending = person("Derval", true);
    const prepared = [
      { ...a, replacement: "Elise Marin" },
      { ...b, replacement: "Mme Elise Marin" },
      { ...c, replacement: "Julien Rivet" },
    ];
    service.prepareReview = vi.fn(async () => ({ prepared: { stamp: "post54", replacements: prepared } }));
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text, detectionEngine: "nemo",
      entities: [
        { index: 0, ...a, source: "model", group: 0, pseudonym: "Elise Marin" },
        { index: 1, ...b, source: "model", group: 0, pseudonym: "Mme Elise Marin", canonicalPseudonym: "Elise Marin" },
        { index: 2, ...c, source: "model", group: 1, pseudonym: "Julien Rivet" },
      ],
      identifierReviews: [{ ...pending, reason: "identity_conflict", candidates: [
        { id: 0, original: "Alix Derval", pseudonym: "Elise Marin", saved: false, compatible: true },
        { id: 1, original: "Mikael Derval", pseudonym: "Julien Rivet", saved: false, compatible: true },
      ] }],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
    const first = await map.findByRole("button", { name: /^Alix Derval\s*Auto/ });
    await waitFor(() => expect(first.closest(".identity-map-group")?.getAttribute("data-export-state")).toBe("active"));
    const group = first.closest(".identity-map-group");
    const variant = map.getByRole("button", { name: /^Mme Alix Derval\s*Auto/ });
    expect(variant.closest(".identity-map-group")).toBe(group);
    expect(variant.title).toBe("Mme Alix Derval → Mme Elise Marin");
    expect(group?.querySelectorAll(".identity-map-connector path")).toHaveLength(3);
    const other = map.getByRole("button", { name: /^Mikael Derval\s*Auto/ }).closest(".identity-map-group");
    expect(other).not.toBe(group);
    expect(other?.querySelectorAll(".identity-map-connector path")).toHaveLength(2);
    expect(map.getByRole("button", { name: /^Derval\s*En attente$/ }).closest(".identity-map-group")?.getAttribute("data-export-state")).toBe("pending");
    expect(button("Exporter le TXT").disabled).toBe(true);
    expect(service.approve).not.toHaveBeenCalled();
  });

  it("does not export an updated plan until the refreshed map is shown", async () => {
    const service = backend();
    const text = "Personne Exemple; rue du Test; 44556677";
    const start = text.indexOf("rue du Test");
    const id = text.indexOf("44556677");
    const person = { start: 0, end: 16, category: "person" as const };
    const address = { start, end: start + 11, category: "address" as const };
    const bank = { start: id, end: id + 8, category: "bank_account" as const };
    const base = [
      { ...person, replacement: "Lina Démo" },
      { ...address, replacement: "avenue Fictive" },
    ];
    service.prepareReview = vi.fn(async (_selection, _token, edits) => ({
      prepared: { stamp: "initial", replacements: [
        ...base, ...(edits.decisions?.[0].action === "substitute" ? [{ ...bank, replacement: "compte vérifié" }] : []),
      ] },
    }));
    vi.mocked(service.approve).mockResolvedValueOnce({ prepared: { stamp: "revised", replacements: [
      ...base, { ...bank, replacement: "compte actualisé" },
    ] } });
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text, entities: [
        { index: 0, ...person, source: "model", group: 0, pseudonym: "Lina Démo" },
        { index: 1, ...address, source: "rule" },
      ], identifierReviews: [{ ...bank, reason: "identifier", candidates: [] }],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
    await map.findByText("avenue Fictive");
    const direct = button("Exporter le TXT");
    expect(direct.disabled).toBe(true);
    fireEvent.change(map.getByLabelText("Filtrer"), { target: { value: "bank_account" } });
    const row = map.getByRole("button", { name: /^44556677/ });
    expect(row.closest(".identity-map-group")?.getAttribute("data-export-state")).toBe("pending");
    fireEvent.click(map.getByRole("button", { name: "À décider" }));
    const inline = map.getByRole("region", { name: "Faut-il masquer ce passage ?" });
    fireEvent.click(within(inline).getByRole("button", { name: "Remplacer cette valeur" }));
    await map.findByText("compte vérifié");
    expect(service.approve).not.toHaveBeenCalled();
    fireEvent.click(direct);
    await map.findByText("compte actualisé");
    expect(service.exportFile).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toContain("La carte a été actualisée");
    fireEvent.click(direct);
    await waitFor(() => expect(service.exportFile).toHaveBeenCalledOnce());
    expect(service.approve).toHaveBeenLastCalledWith(selection, draft.token, {
      excluded: [], added: [], decisions: [{ action: "substitute" }],
    }, "revised");
  });

  it("shows the affected occurrence and sends the specific identity, separate and keep decisions", async () => {
    const service = backend();
    const text = "Mme Petit écrit. Mme Petit répond. Mme Petit signe.";
    const candidates = [
      { id: 8, original: "Anne Petit", pseudonym: "Léna Valin", saved: true, compatible: true },
      { id: 9, original: "Sara Petit", pseudonym: "Lise Lenoir", saved: false, compatible: true },
    ];
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text, entities: [],
      identifierReviews: [...text.matchAll(/Petit/g)].map((match) => {
        const start = new TextEncoder().encode(text.slice(0, match.index)).length;
        return { start, end: start + 5, category: "person", reason: "identity_conflict", candidates };
      }),
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await openDecisions();
    const review = within(await screen.findByRole("region", { name: "À qui appartient ce passage ?" }));
    expect(review.getAllByText("Petit", { selector: "mark" })[0]).toBeTruthy();
    expect(review.getByRole("button", { name: /Anne Petit.*Léna Valin.*dossier/ })).toBeTruthy();
    expect(review.getByRole("button", { name: /Sara Petit.*Lise Lenoir/ })).toBeTruthy();
    fireEvent.click(review.getByRole("button", { name: /Associer à Anne Petit/ }));
    expect(screen.getByText("1 / 3 décisions vérifiées")).toBeTruthy();
    fireEvent.click(button("Créer une identité distincte"));
    expect(button("Aperçu avant export").disabled).toBe(false);
    expect(screen.getByText("2 / 3 décisions vérifiées")).toBeTruthy();
    const map = within(screen.getByRole("region", { name: "Carte des identités" }));
    fireEvent.click(map.getAllByRole("button", { name: /^Petit/ })[1]);
    expect(button("Créer une identité distincte").getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(button(/Associer à Sara Petit/));
    expect(screen.getByText("2 / 3 décisions vérifiées")).toBeTruthy();
    expect(screen.getByText("Ce texte sera visible tel quel dans le fichier exporté.")).toBeTruthy();
    expect(button("Aperçu avant export").disabled).toBe(false);
    fireEvent.click(button("Conserver en clair"));
    fireEvent.click(button("Aperçu avant export"));
    await screen.findByRole("heading", { name: "Aperçu avant export" });
    expect(service.approve).toHaveBeenCalledWith(selection, draft.token, {
      excluded: [], added: [],
      decisions: [{ action: "link", candidate: 0 }, { action: "link", candidate: 1 }, { action: "keep" }],
    });
  });

  it("applies a link only to shown compatible occurrences and reopens the same choices from preview", async () => {
    const service = backend();
    const text = "Identifiant : 12345678. Mme Petit écrit. Mme Petit répond. Mme Petit signe.";
    const a = { id: 8, original: "Anne Petit", pseudonym: "Léna Valin", saved: true, compatible: true };
    const b = { id: 9, original: "Sara Petit", pseudonym: "Lise Lenoir", saved: false, compatible: true };
    const identifierStart = text.indexOf("12345678");
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, text, entities: [],
      identifierReviews: [
        { start: identifierStart, end: identifierStart + 8, category: "bank_account", reason: "identifier", candidates: [] },
        ...[...text.matchAll(/Petit/g)].map((match, index) => {
          const start = new TextEncoder().encode(text.slice(0, match.index)).length;
          return {
            start, end: start + 5, category: "person" as const, reason: "identity_conflict" as const,
            candidates: index === 2 ? [b] : [a],
          };
        }),
      ],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await openDecisions();
    await screen.findByRole("heading", { name: "À qui appartient ce passage ?" });
    expect(screen.getByText("4 décisions restantes")).toBeTruthy();
    fireEvent.change(screen.getByRole("combobox", { name: "Langue de la revue" }), { target: { value: "en" } });
    expect(screen.getByRole("heading", { name: "Who does this passage refer to?" })).toBeTruthy();
    fireEvent.click(screen.getByText("View the 2 compatible occurrences", { selector: "summary" }));
    expect(within(screen.getByRole("region", { name: "Who does this passage refer to?" })).getAllByText("Petit", { selector: "mark" })).toHaveLength(3);
    fireEvent.click(button("Link all 2 occurrences to Anne Petit"));
    expect(screen.getByText("2 decisions remaining")).toBeTruthy();
    expect(button(/Link to Sara Petit/)).toBeTruthy();
    fireEvent.click(button("Create a separate identity"));
    expect(screen.getByRole("heading", { name: "Should this passage be masked?" })).toBeTruthy();
    fireEvent.click(button("Replace this value"));
    fireEvent.click(button("Preview before export"));
    await screen.findByRole("heading", { name: "Preview before export" });
    const firstDecisions = {
      added: [], excluded: [], decisions: [
        { action: "substitute" }, { action: "link", candidate: 0 },
        { action: "link", candidate: 0 }, { action: "separate" },
      ],
    };
    expect(service.approve).toHaveBeenLastCalledWith(selection, draft.token, firstDecisions);
    fireEvent.click(button("Edit decisions"));
    await screen.findByRole("main", { name: "Review the document" });
    expect(service.resumeReview).toHaveBeenCalledWith(selection, draft.token);
    expect(screen.getByText("0 decisions remaining")).toBeTruthy();
    expect(service.exportFile).not.toHaveBeenCalled();
    fireEvent.click(button("Preview before export"));
    await screen.findByRole("heading", { name: "Preview before export" });
    expect(service.approve).toHaveBeenLastCalledWith(selection, draft.token, firstDecisions);
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("locates a late assignment conflict and removes the conflicting manual selection", async () => {
    const service = backend();
    vi.mocked(service.approve).mockResolvedValueOnce({ conflict: { start: 15, end: 21 }, issue: "identity" });
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await screen.findByRole("main", { name: "Vérifier le document" });
    const preview = screen.getByLabelText("Texte original du document");
    const range = document.createRange();
    const node = preview.lastChild!;
    range.setStart(node, node.textContent!.indexOf("Valeur"));
    range.setEnd(node, node.textContent!.length);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.mouseUp(preview);
    fireEvent.click(button("Ajouter cette mention"));
    fireEvent.click(button("Aperçu avant export"));
    const warning = await screen.findByRole("alert");
    expect(within(warning).getByText("Valeur", { selector: "mark" })).toBeTruthy();
    fireEvent.click(button("Retirer cet ajout en conflit"));
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.click(button("Aperçu avant export"));
    await screen.findByRole("heading", { name: "Aperçu avant export" });
    expect(service.approve).toHaveBeenLastCalledWith(selection, draft.token, { added: [], excluded: [] });
  });

  it("locates a preparation failure and replaces the same manual range with a neutral mask", async () => {
    const service = backend();
    service.prepareReview = vi.fn(async (_scope: CaseReview["selection"], _token: string, edits: ReviewEdits) => {
      const manual = edits.added[0];
      if (manual?.category === "phone_number") {
        return { conflict: { start: manual.start, end: manual.end }, issue: "replacement" as const };
      }
      return { prepared: { stamp: "verified", replacements: [] } };
    });
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await screen.findByRole("main", { name: "Vérifier le document" });
    const preview = screen.getByLabelText("Texte original du document");
    const range = document.createRange();
    const node = preview.lastChild!;
    range.setStart(node, node.textContent!.indexOf("Valeur"));
    range.setEnd(node, node.textContent!.length);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.mouseUp(preview);
    const form = await screen.findByRole("form", { name: "Ajouter cette mention" });
    fireEvent.change(within(form).getByLabelText("Catégorie du passage sélectionné"), { target: { value: "phone_number" } });
    fireEvent.click(within(form).getByRole("button", { name: "Ajouter cette mention" }));

    const warning = await screen.findByRole("alert");
    expect(within(warning).getByText("Valeur", { selector: "mark" })).toBeTruthy();
    expect(button("Exporter le TXT").disabled).toBe(true);
    fireEvent.click(within(warning).getByRole("button", { name: "Protéger comme donnée sensible" }));
    await waitFor(() => {
      expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].added).toEqual([
        { start: 15, end: 21, category: "sensitive_data" },
      ]);
    });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(service.approve).not.toHaveBeenCalled();
  });

  it("recovers a review after an IPC error and permits cancellation after invalid edits", async () => {
    const service = backend();
    vi.mocked(service.pickDocument).mockRejectedValueOnce("processing_failed");
    vi.mocked(service.approve).mockRejectedValueOnce("invalid_review");
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const review = await screen.findByRole("main", { name: "Vérifier le document" });
    expect(service.review).toHaveBeenCalledWith(selection, null);
    fireEvent.click(button("Aperçu avant export"));
    expect((await within(review).findByRole("alert")).textContent).toContain("n’a pas pu être préparée");
    fireEvent.click(button("Annuler la revue"));
    await waitFor(() => expect(screen.queryByRole("main", { name: "Vérifier le document" })).toBeNull());
    expect(service.cancel).toHaveBeenCalledWith(selection, draft.token);
  });

  it("rejects an Office drop and discards a late drop from a different case", async () => {
    const service = backend();
    await openFirst(service);
    act(() => drop({ status: "finished", selection, result: { Err: "unsupported_file" } }));
    expect((await screen.findByRole("alert")).textContent).toContain("TXT UTF-8 ou un PDF");
    fireEvent.click(button(second.name));
    await screen.findByRole("heading", { name: second.name });
    act(() => drop({ status: "finished", selection, result: { Ok: reviewResult(draft) } }));
    expect(service.review).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("uses the PDF review workspace for drops and shows page provenance and TXT layout loss", async () => {
    const service = backend();
    const pdf = {
      ...draft, filename: "Contrat.pdf", format: "pdf" as const, text: "Élodie\n\nBrumelle",
      pageStarts: [0, 9], wrappedTablePages: [2], entities: [],
      identifierReviews: [{
        start: 9, end: 17, category: "person" as const, reason: "identity_conflict" as const,
        candidates: [{ id: 1, original: "Élodie Brumelle", pseudonym: "Lucie Colin", saved: true, compatible: true }],
      }],
    };
    vi.mocked(service.approve).mockResolvedValueOnce({
      token: pdf.token, filename: "Contrat.anon.txt", substitutions: 1, text: "Élodie\n\nColin",
    });
    await openFirst(service);
    act(() => drop({ status: "started", selection }));
    act(() => drop({ status: "finished", selection, result: { Ok: reviewResult(pdf) } }));
    const review = await screen.findByRole("main", { name: "Vérifier le document" });
    await openDecisions();
    expect(within(review).getByText(/Plusieurs identités possibles.*Page 2/)).toBeTruthy();
    expect(within(review).getByText("La mise en page du PDF est perdue lors de l’export en TXT.")).toBeTruthy();
    expect(within(review).getByText("Vérifiez les mots regroupés dans les cellules de tableau multilignes. Pages : 2.")).toBeTruthy();
    expect(button("Aperçu avant export").disabled).toBe(false);
    fireEvent.click(button(/Associer à Élodie Brumelle/));
    fireEvent.click(button("Aperçu avant export"));
    await screen.findByRole("heading", { name: "Aperçu avant export" });
    expect(screen.getByText("Contrat.anon.txt")).toBeTruthy();
    fireEvent.click(button("Exporter le TXT"));
    await waitFor(() => expect(service.exportFile).toHaveBeenCalledWith(selection, pdf.token, "Contrat.anon.txt"));
  });

  it("explains unsupported PDF imports in French and English without parser details", async () => {
    const service = backend();
    vi.mocked(service.pickDocument).mockRejectedValueOnce("pdf_unreliable_text");
    vi.mocked(service.review).mockResolvedValueOnce(null);
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    expect((await screen.findByRole("alert")).textContent).toContain("Exportez le document source en TXT UTF-8");
    fireEvent.click(button("Réglages"));
    fireEvent.change(screen.getByRole("combobox", { name: "Langue de la revue" }), { target: { value: "en" } });
    act(() => drop({ status: "finished", selection, result: { Err: "pdf_image_content" } }));
    expect((await screen.findByRole("alert")).textContent).toContain("Open a text-only PDF or a UTF-8 TXT file");
  });

  it("welcomes a first start without a detection model, and installs only on request", async () => {
    const service = backend();
    vi.mocked(service.initialize).mockResolvedValue({ cases: [], issues: [] });
    vi.mocked(service.modelStatus).mockResolvedValue({ state: "failed", error: "model_missing", ocr: { state: "ready" } });
    renderBackend(service);
    await screen.findByRole("heading", { name: "Bienvenue dans PseudoCraft" });
    expect(screen.queryByText("Afficher les détails techniques")).toBeNull();
    expect(service.downloadModels).not.toHaveBeenCalled();
    fireEvent.click(button("Télécharger GLiNER"));
    await waitFor(() => expect(service.downloadModels).toHaveBeenCalledExactlyOnceWith("gliner"));
    fireEvent.click(button("Continuer sans installer"));
    expect(button("Créer un dossier")).toBeTruthy();
  });

  it("leaves the welcome screen for the name form when a new case is asked from the sidebar", async () => {
    const service = backend();
    vi.mocked(service.initialize).mockResolvedValue({ cases: [], issues: [] });
    vi.mocked(service.modelStatus).mockResolvedValue({ state: "failed", error: "model_missing", ocr: { state: "ready" } });
    renderBackend(service);
    await screen.findByRole("heading", { name: "Bienvenue dans PseudoCraft" });
    fireEvent.click(button("Nouveau dossier"));
    expect(screen.queryByRole("heading", { name: "Bienvenue dans PseudoCraft" })).toBeNull();
    expect(screen.getByRole("textbox", { name: "Nom du dossier" })).toBeTruthy();
  });

  const missingPieces = { ocr: { state: "failed", error: "ocr_model_missing" }, orientation: { state: "failed", error: "ocr_model_missing" },
    slanet: { state: "failed", error: "ocr_model_missing" }, nemo: { state: "failed", error: "nemo_model_missing" } } as const;
  /** A first start of the names version, from the file the native test checks.
   * The old GLiNER is absent there too: nothing may speak of it. */
  const namesStatus = (): ModelStatus => ({ state: "failed", error: "model_missing", ...missingPieces,
    contextual: namesContextual as NonNullable<ModelStatus["contextual"]> });
  const stepSizes = [["detection", 1_155_000_000], ["reading", 0], ["orientation", 7_000_000], ["tables", 8_000_000]] as const;
  /** Sizes of an installation, `held` steps being already on disk. */
  const installation = (held: string[] = [], interrupted?: string) => ({
    repository: "exemple/modele", revision: "0123456789012345678901234567890123456789",
    total: 1_170_000_000, free: 50_000_000_000, old: 1_200_000_000,
    steps: stepSizes.map(([step, bytes]) => ({ step, bytes, received: held.includes(step) ? bytes : 0, interrupted: step === interrupted })),
  });
  function namesBackend(cases: CaseSummary[] = [], status = namesStatus()) {
    const service = backend();
    vi.mocked(service.initialize).mockResolvedValue({ cases, issues: [] });
    vi.mocked(service.modelStatus).mockResolvedValue(status);
    service.modelInstallation = vi.fn().mockResolvedValue(installation());
    service.installModels = vi.fn();
    service.importModelsFolder = vi.fn().mockResolvedValue(false);
    return service;
  }
  const cells = () => screen.getAllByRole("cell").map((cell) => cell.textContent!.replace(/\s/g, " "));
  function onlyTheModelsBlock() {
    expect(screen.getByRole("button", { name: /Tout installer \(1,17\sGo\)/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Importer depuis un dossier" })).toBeTruthy();
    expect(cells()).toEqual(["À installer (1,16 Go)", "À installer (0 Mo)", "À installer (7 Mo)", "À installer (8 Mo)"].map((text, at) => at === 1 ? cells()[1] : text));
    expect(screen.getByRole("rowheader", { name: "Détection des noms et données (GLiNER2.5)" })).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/GLiNER(?!2\.5)|C11|N0|NeMo|Qwen|[Ff]acultati/);
    expect(screen.queryByRole("button", { name: /Télécharger/ })).toBeNull();
    expect(screen.queryByRole("group", { name: /Moteur|Périphérique|Assistance/ })).toBeNull();
  }

  it("shows a first start of the names version the models block only", async () => {
    renderBackend(namesBackend());
    await screen.findByRole("heading", { name: "Bienvenue dans PseudoCraft" });
    await screen.findByRole("button", { name: /Tout installer/ });
    onlyTheModelsBlock();
  });

  it("asks to read the copy again in the names version, with its version in the settings", async () => {
    renderBackend(namesBackend());
    expect(await screen.findByText("Relisez toujours la copie avant de la partager\u00a0: PseudoCraft peut laisser passer un nom.", { normalizer: (text) => text })).toBeTruthy();
    expect(screen.queryByText(/Import expérimental|Version d’essai/)).toBeNull();
    fireEvent.click(button("Continuer sans installer"));
    fireEvent.click(button("Réglages"));
    fireEvent.change(screen.getByRole("combobox"), { target: { value: "en" } });
    expect(screen.getByText("Always read the copy before sharing it: PseudoCraft can miss a name.")).toBeTruthy();
    expect(screen.getByText("PseudoCraft 0.2.0")).toBeTruthy();
  });

  it("shows the options of the names version the same block, with nothing to choose", async () => {
    renderBackend(namesBackend([first]));
    fireEvent.click(await screen.findByRole("button", { name: "Réglages" }));
    await screen.findByRole("button", { name: /Tout installer/ });
    onlyTheModelsBlock();
    expect(screen.getByText("Afficher les détails techniques")).toBeTruthy();
    expect(screen.getByText("exemple/modele")).toBeTruthy();
    expect(screen.getByText(/version précédente restent .*1,20\sGo.*Aucun n’est supprimé/)).toBeTruthy();
    // The language alone: no engine, profile or detector.
    expect(screen.getAllByRole("combobox")).toHaveLength(1);
  });

  it("offers only what is missing or damaged, and to resume what was cut", async () => {
    const status = { ...namesStatus(), nemo: { state: "ready" }, ocr: { state: "ready" }, slanet: { state: "failed", error: "ocr_model_invalid" } } as ModelStatus;
    const service = namesBackend([], status);
    vi.mocked(service.modelInstallation!).mockResolvedValue(installation(["detection", "reading", "tables"]));
    renderBackend(service);
    await screen.findByRole("button", { name: /Installer ce qui manque \(15\sMo\)/ });
    expect(cells()).toEqual(["Installé", "Installé", "À installer (7 Mo)", "Abîmé : à réinstaller"]);
    cleanup();
    const cut = namesBackend([], status);
    vi.mocked(cut.modelInstallation!).mockResolvedValue(installation(["detection", "reading", "tables"], "orientation"));
    renderBackend(cut);
    await screen.findByRole("button", { name: "Reprendre" });
    expect(cells()[2]).toBe("Incomplet : à reprendre");
  });

  it("says everything is ready, without a button", async () => {
    const pieces = { state: "ready" } as const;
    const service = namesBackend([first], { ...namesStatus(), nemo: pieces, ocr: pieces, orientation: pieces, slanet: pieces });
    renderBackend(service);
    fireEvent.click(await screen.findByRole("button", { name: "Réglages" }));
    expect(await screen.findByText("Tout est prêt. Fonctionne hors ligne.")).toBeTruthy();
    expect(cells()).toEqual(["Installé", "Installé", "Installé", "Installé"]);
    expect(screen.queryByRole("button", { name: /installer|Importer/i })).toBeNull();
  });

  it("says a model is missing when a document is imported, and opens the installation", async () => {
    const service = namesBackend([first]);
    vi.mocked(service.pickDocument).mockRejectedValue("nemo_model_missing");
    renderBackend(service);
    fireEvent.click(await screen.findByRole("button", { name: first.name }));
    fireEvent.click(await screen.findByRole("button", { name: "Choisir un document" }));
    expect(await screen.findByText(/Un modèle manque sur cet ordinateur/)).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/GLiNER/);
    fireEvent.click(button("Ouvrir l’installation"));
    expect(await screen.findByRole("button", { name: /Tout installer/ })).toBeTruthy();
  });

  it("installs every model with one click, shows the bytes and can be cancelled", async () => {
    const service = backend();
    vi.mocked(service.initialize).mockResolvedValue({ cases: [], issues: [] });
    const status: ModelStatus = { state: "idle", ocr: { state: "failed", error: "ocr_model_missing" },
      nemo: { state: "failed", error: "nemo_model_missing" },
      contextual: namesContextual as NonNullable<ModelStatus["contextual"]> };
    let current = status;
    vi.mocked(service.modelStatus).mockImplementation(async () => current);
    let stop: (reason: string) => void = () => undefined;
    service.modelInstallation = vi.fn().mockResolvedValue(installation());
    service.installModels = vi.fn().mockImplementation(() => new Promise<void>((_, reject) => {
      current = { ...status, installation: { step: "detection", received: 640_000_000, total: 1_170_500_000 } };
      stop = reject;
    }));
    service.cancelModelInstallation = vi.fn().mockImplementation(async () => { current = status; stop("model_download"); });
    service.importModelsFolder = vi.fn().mockResolvedValue(false);
    renderBackend(service);
    const install = await screen.findByRole("button", { name: /Tout installer \(1,17\sGo\)/ });
    expect(cells()).toHaveLength(4);
    expect(service.installModels).not.toHaveBeenCalled();
    fireEvent.click(install);
    await screen.findByText("En cours…");
    expect(await screen.findByText(/640\sMo \/ 1,17\sGo/)).toBeTruthy();
    // The installation goes on behind: the way out of this screen says so.
    expect(button("Continuer pendant l’installation")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Continuer sans installer" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
    expect(await screen.findByText(/le modèle n’est pas en cause/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Importer depuis un dossier" })).toBeTruthy();
  });

  it("follows the check of the transcription models until it ends, and counts small files", async () => {
    const service = backend();
    vi.mocked(service.initialize).mockResolvedValue({ cases: [], issues: [] });
    const ready = { state: "ready" as const };
    const others: ModelStatus = { state: "idle", ocr: ready, orientation: ready, slanet: ready, nemo: ready,
      contextual: namesContextual as NonNullable<ModelStatus["contextual"]> };
    let current: ModelStatus = { ...others, transcription: { state: "loading" } };
    vi.mocked(service.modelStatus).mockImplementation(async () => current);
    const sizes = installation();
    const rows = sizes.steps.map((step) => ({ ...step, received: step.bytes }));
    // Both models are there: only their licences, a few kilobytes, are not.
    service.modelInstallation = vi.fn().mockImplementation(async () => ({ ...sizes, steps: [...rows,
      { step: "transcription", bytes: 849_000_000, received: 848_976_000, interrupted: false }] }));
    service.installModels = vi.fn();
    service.importModelsFolder = vi.fn().mockResolvedValue(false);
    renderBackend(service);
    fireEvent.click(await screen.findByRole("button", { name: "Réglages" }));
    await screen.findByText("Vérification…");
    expect(screen.queryByText("En cours…")).toBeNull();
    current = { ...others, transcription: ready };
    await screen.findByText("Tout est prêt. Fonctionne hors ligne.");
    current = { ...others, transcription: { state: "failed", error: "model_missing" } };
    fireEvent.click(screen.getByRole("button", { name: "Retour au dossier" }));
    window.dispatchEvent(new CustomEvent("pseudocraft:models-changed"));
    fireEvent.click(await screen.findByRole("button", { name: "Réglages" }));
    expect(await screen.findByRole("button", { name: /Installer ce qui manque \(moins de 1\sMo\)/ })).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/849\sMo|\b0\sMo/);
  });

  it("says that a prepared folder is being copied, with nothing to cancel", async () => {
    const service = backend();
    vi.mocked(service.initialize).mockResolvedValue({ cases: [], issues: [] });
    const status: ModelStatus = { state: "idle", ocr: { state: "ready" }, nemo: { state: "failed", error: "nemo_model_missing" },
      contextual: namesContextual as NonNullable<ModelStatus["contextual"]> };
    let current = status;
    vi.mocked(service.modelStatus).mockImplementation(async () => current);
    service.modelInstallation = vi.fn().mockResolvedValue({ ...installation(), free: null });
    service.installModels = vi.fn();
    service.importModelsFolder = vi.fn().mockImplementation(() => new Promise<boolean>(() => {
      current = { ...status, installation: { received: 0, total: 0 } };
    }));
    renderBackend(service);
    fireEvent.click(await screen.findByRole("button", { name: "Importer depuis un dossier" }));
    expect(await screen.findByText("Vérification et copie en cours")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Annuler" })).toBeNull();
    expect(service.installModels).not.toHaveBeenCalled();
  });

  it("does not replace existing cases or a pending recovery with the welcome screen", async () => {
    for (const startup of [{ cases: [first], issues: [] }, { cases: [], issues: [{ operationId: "x", error: "intervention_required" as const }] }]) {
      const service = backend();
      vi.mocked(service.initialize).mockResolvedValue(startup);
      vi.mocked(service.modelStatus).mockResolvedValue({ state: "failed", error: "model_missing", ocr: { state: "ready" } });
      renderBackend(service);
      await screen.findByRole("button", { name: "Gérer les modèles locaux" });
      expect(screen.queryByRole("heading", { name: "Bienvenue dans PseudoCraft" })).toBeNull();
      cleanup();
    }
  });

  it("shows the reading on its own screen and keeps a pasted answer across it", async () => {
    const service = backend();
    let fail!: (error: string) => void;
    vi.mocked(service.pickDocument).mockImplementation(() => new Promise((_, reject) => { fail = reject; }));
    await openFirst(service);
    goTo("restauration");
    fireEvent.change(screen.getByRole("textbox", { name: "Réponse IA" }), { target: { value: "Brouillon" } });
    goTo("dossier");
    fireEvent.click(button(/Choisir un document/));
    act(() => progress({ selection, importId: 1, stage: "review" }));
    expect(screen.getByRole("heading", { name: "Lecture du document" })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: first.name })).toBeNull();
    fireEvent.click(button("Annuler"));
    await waitFor(() => expect(service.cancelImport).toHaveBeenCalledWith(selection, 1));
    await act(async () => fail("import_cancelled"));
    await screen.findByText("Import annulé.");
    expect(screen.queryByRole("heading", { name: "Lecture du document" })).toBeNull();
    goTo("restauration");
    expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Réponse IA" }).value).toBe("Brouillon");
  });

  it("keeps technical settings folded, and returns to the case from the sidebar", async () => {
    const service = backend();
    service.setModelPreferences = vi.fn();
    vi.mocked(service.modelStatus).mockResolvedValue({ state: "idle", ocr: { state: "ready" }, contextual: {
      contextual_enabled: false, automatic_downloads: false, cache: { state: "idle" }, detection_engine: "m8",
    } });
    await openFirst(service);
    fireEvent.click(button("Réglages"));
    expect(document.activeElement).toBe(screen.getByRole("heading", { name: "Réglages" }));
    expect(button("Réglages").getAttribute("aria-current")).toBe("page");
    expect(button(first.name).getAttribute("aria-current")).toBeNull();
    const technical = (await screen.findByText("Afficher les détails techniques")).closest("details")!;
    expect(technical.open).toBe(false);
    expect(within(technical).getByRole("group", { name: "Moteur de détection" })).toBeTruthy();
    fireEvent.click(button(first.name));
    expect(screen.getByRole("heading", { name: first.name })).toBeTruthy();
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
    expect(service.open).toHaveBeenCalledTimes(1);
  });

  it("gates duplicate export, handles cancellation and permits a new destination after collision", async () => {
    const service = backend();
    let finish!: () => void;
    vi.mocked(service.exportFile)
      .mockImplementationOnce(() => new Promise((resolve) => { finish = () => resolve(null); }))
      .mockRejectedValueOnce("destination_occupied")
      .mockResolvedValueOnce({ ...published, destinationPath: "C:\\Autre dossier\\Transcription revue.txt" });
    await openFirst(service);
    await approveByPicker();
    fireEvent.click(button("Exporter le TXT"));
    expect(button("Export en cours…").disabled).toBe(true);
    fireEvent.click(button("Export en cours…"));
    expect(service.exportFile).toHaveBeenCalledTimes(1);
    expect(button(second.name).disabled).toBe(true);
    expect(screen.queryByText("Fichier TXT exporté.")).toBeNull();
    await act(async () => finish());
    await screen.findByText("Export annulé.");
    fireEvent.click(button("Exporter le TXT"));
    expect((await screen.findByRole("alert")).textContent).toContain("existe déjà");
    fireEvent.click(button("Exporter le TXT"));
    await screen.findByText("Fichier TXT exporté.");
    // Renaming and selecting a folder now happen in the native dialog, not the WebView.
    expect(service.exportFile).toHaveBeenLastCalledWith(selection, draft.token, "synthétique.anon.txt");
  });

  it("refuses an obsolete revision and discards the approved plan", async () => {
    const service = backend();
    vi.mocked(service.exportFile).mockRejectedValueOnce("stale_revision");
    await openFirst(service);
    await approveByPicker();
    fireEvent.click(button("Exporter le TXT"));
    expect((await screen.findByRole("alert")).textContent).toContain("Analysez de nouveau");
    expect(screen.queryByRole("button", { name: "Exporter le TXT" })).toBeNull();
    expect(screen.queryByText("Fichier TXT exporté.")).toBeNull();
    expect(service.history).toHaveBeenCalledWith(selection);
  });

  it("preserves pasted BOM and CRLF in the text sent for restoration", async () => {
    const service = backend();
    await openFirst(service);
    goTo("restauration");
    const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Réponse IA" });
    fireEvent.paste(input, { clipboardData: { types: ["text/plain"], getData: () => "\uFEFFPremière ligne\r\nDeuxième ligne\r\n" } });
    input.setSelectionRange("\uFEFFPremière ligne\n".length, "\uFEFFPremière ligne\n".length);
    fireEvent.paste(input, { clipboardData: { types: ["text/plain"], getData: () => "Ajout\r\n" } });
    const exact = "\uFEFFPremière ligne\r\nAjout\r\nDeuxième ligne\r\n";
    await waitFor(() => expect(service.restore).toHaveBeenLastCalledWith(selection, exact));
    const copy = await screen.findByRole("button", { name: "Copier le résultat" });
    fireEvent.click(copy);
    await screen.findByText("Résultat copié.");
    expect(service.copyText).toHaveBeenCalledWith(selection, exact);
  });

  it("displays published, interrupted, abandoned and ambiguous entries and verifies the current file", async () => {
    const service = backend();
    vi.mocked(service.initialize).mockResolvedValue({ cases: [first], issues: [{ operationId: "attention", error: "intervention_required" }] });
    vi.mocked(service.open).mockResolvedValue({ ...firstView, documents: [
      published,
      { ...published, id: "pending", sourceName: "en-cours.txt", state: "ready" },
      { ...published, id: "aborted", sourceName: "abandonné.txt", state: "aborted" },
      { ...published, id: "attention", sourceName: "ambigu.txt", state: "attention" },
    ] });
    vi.mocked(service.verify).mockRejectedValueOnce("artifact_missing").mockRejectedValueOnce("artifact_changed");
    await openFirst(service);
    goTo("dossier");
    expect(screen.getByText("Des exports nécessitent une intervention.")).toBeTruthy();
    expect(screen.getByText("Export interrompu")).toBeTruthy();
    expect(screen.getByText("Export abandonné")).toBeTruthy();
    expect(screen.getByText("Intervention nécessaire")).toBeTruthy();
    expect(service.verify).not.toHaveBeenCalled();
    const details = screen.getByText(published.sourceName).closest("li")!.querySelector("details")!;
    expect(details.open).toBe(false);
    fireEvent.click(within(details).getByText("Informations de traitement"));
    expect(details.open).toBe(true);
    fireEvent.click(button("Vérifier le fichier"));
    await screen.findByText(/Le fichier exporté est manquant/);
    expect(screen.getByText(published.sourceName)).toBeTruthy();
    expect(service.verify).toHaveBeenCalledWith(selection, published.id);
    fireEvent.click(button("Vérifier le fichier"));
    await screen.findByText(/Le fichier exporté a été remplacé ou modifié/);
  });

  it("hides and re-shows an export without asking to remove the file", async () => {
    const service = backend();
    vi.mocked(service.open).mockResolvedValueOnce({ ...firstView, documents: [published] });
    service.setExportHistoryHidden = vi.fn(async (_scope, _id, hidden) => ({
      ...firstView, documents: [{ ...published, historyHidden: hidden }],
    }));
    await openFirst(service);
    goTo("dossier");
    const entry = screen.getByText(published.sourceName).closest("li")!;
    expect(within(entry.querySelector("details")!).getByText("Informations de traitement")).toBeTruthy();
    const hide = within(entry).getByRole("button", { name: "Retirer de l’historique" });
    expect(hide.parentElement).toBe(within(entry).getByRole("button", { name: "Copier le fichier" }).parentElement);
    fireEvent.click(hide);
    await screen.findByText("Export retiré de l’historique. Le fichier reste sur le disque.");
    expect(screen.queryByRole("button", { name: "Ouvrir le dossier" })).toBeNull();
    expect(service.setExportHistoryHidden).toHaveBeenLastCalledWith(selection, published.id, true);
    expect(service.delete).not.toHaveBeenCalled();

    goTo("dossier");
    fireEvent.click(screen.getByText("Afficher les exports retirés (1)"));
    fireEvent.click(button("Réafficher dans l’historique"));
    await screen.findByText("Export réaffiché dans l’historique.");
    expect(service.setExportHistoryHidden).toHaveBeenLastCalledWith(selection, published.id, false);
    expect(button("Ouvrir le dossier")).toBeTruthy();
  });

  it("restores without asking which dictionary, and names each category found", async () => {
    const service = backend();
    vi.mocked(service.open).mockResolvedValueOnce({ ...firstView, documents: [published] });
    vi.mocked(service.restore).mockResolvedValue({ plain_text: "Éloïse, à Combefauve.", restored_count: 2, segments: [
      { text: "Éloïse", is_restored: true, original_pseudonym: "Léo", category: "person" },
      { text: ", à ", is_restored: false, original_pseudonym: null },
      { text: "Combefauve", is_restored: true, original_pseudonym: "Ville A", category: "location" },
      { text: ".", is_restored: false, original_pseudonym: null },
    ] });
    await openFirst(service);
    goTo("restauration");
    const workspace = screen.getByRole("region", { name: "Retrouver les vrais noms" });
    expect(within(workspace).queryByRole("combobox")).toBeNull();
    expect(screen.queryByText(/Correspondances à utiliser|aaaaaaaa|cccccccc/)).toBeNull();
    fireEvent.change(within(workspace).getByRole("textbox", { name: "Réponse IA" }), { target: { value: "Léo, à Ville A." } });
    await within(workspace).findByText("Éloïse");
    expect(service.restore).toHaveBeenLastCalledWith(selection, "Léo, à Ville A.");
    expect(within(workspace).getByText("Éloïse").className).toBe("of-personne");
    expect(within(workspace).getByText("Combefauve").className).toBe("of-lieu");
    const legend = within(workspace).getByRole("list", { name: "Légende" });
    expect(within(legend).getAllByRole("listitem").map((item) => item.textContent)).toEqual(["personne", "lieu"]);
    fireEvent.click(within(workspace).getByRole("button", { name: "Copier le résultat" }));
    await within(workspace).findByText("Résultat copié.");
    expect(service.copyText).toHaveBeenLastCalledWith(selection, "Léo, à Ville A.");
  });

  it("offers the two large actions of a case before anything was saved", async () => {
    const service = backend();
    await openFirst(service);
    expect(screen.getByRole("heading", { name: "Anonymiser un document" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Retrouver les vrais noms" })).toBeTruthy();
    expect(screen.queryByText("Vous avez la réponse de l’IA ?")).toBeNull();
  });

  it("cites only TXT in the warning when the names dictionary reads the documents", async () => {
    const service = backend();
    vi.mocked(service.modelStatus).mockResolvedValue({ state: "idle", ocr: { state: "ready" }, contextual: {
      contextual_enabled: false, automatic_downloads: false, detection_engine: "nemo",
      nemo_detector: "gliner25_c11_names", cache: { state: "idle" },
    } });
    await openFirst(service);
    const warning = await screen.findByText(/Import expérimental TXT —/);
    expect(warning.textContent).toContain("sans données client");
    expect(warning.textContent).not.toContain("PDF");
  });

  it("discards a late restoration when switching dossiers", async () => {
    const service = backend();
    vi.mocked(service.open).mockResolvedValueOnce({ ...firstView, documents: [published] });
    let finish!: (value: DeanonymizeResult) => void;
    vi.mocked(service.restore).mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    await openFirst(service);
    expect(screen.getByRole("heading", { name: "Vous avez la réponse de l’IA ?" })).toBeTruthy();
    goTo("restauration");
    fireEvent.change(screen.getByRole("textbox", { name: "Réponse IA" }), { target: { value: "Léo" } });
    await waitFor(() => expect(service.restore).toHaveBeenCalledWith(selection, "Léo"));
    fireEvent.click(button(second.name));
    await screen.findByRole("heading", { name: second.name });
    goTo("restauration");
    expect(screen.getByRole("textbox", { name: "Réponse IA" })).toHaveProperty("value", "");
    await act(async () => finish(result("Ancienne identité")));
    expect(screen.queryByText("Ancienne identité")).toBeNull();
    expect(button("Copier le résultat").disabled).toBe(true);
  });

  it("filters ordinary exports without hiding an operation requiring intervention", async () => {
    const service = backend();
    vi.mocked(service.open).mockResolvedValueOnce({ ...firstView, documents: [published, {
      ...published, id: "intervention", sourceName: "à relire.txt", state: "attention",
    }] });
    await openFirst(service);
    goTo("dossier");
    fireEvent.change(screen.getByRole("searchbox", { name: "Rechercher un document" }), { target: { value: "introuvable" } });
    expect(screen.queryByText(published.sourceName)).toBeNull();
    expect(screen.getByText("à relire.txt")).toBeTruthy();
    expect(screen.getByText("Intervention nécessaire")).toBeTruthy();
    goTo("dossier");
    expect(button(/Choisir un document/)).toBeTruthy();
  });

  it("requires explicit deletion confirmation and keeps a blocked deletion visible", async () => {
    const service = backend();
    vi.mocked(service.delete).mockRejectedValueOnce("intervention_required");
    await openFirst(service);
    fireEvent.click(button("Supprimer Dossier A"));
    const dialog = screen.getByRole("dialog");
    expect(dialog.textContent).toContain("ne pourra plus restaurer");
    expect(service.delete).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByRole("button", { name: "Supprimer" }));
    expect(service.delete).toHaveBeenCalledWith(first.id);
    expect((await within(dialog).findByRole("alert")).textContent).toContain("nécessite une intervention");
    expect(button(first.name).getAttribute("aria-current")).toBe("true");
    fireEvent.click(within(dialog).getByRole("button", { name: "Supprimer" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: first.name })).toBeNull());
    expect(button(second.name)).toBeTruthy();
  });
});

it("edits real review payloads from the identity map, with per-occurrence undo and UTF-8 search", async () => {
  const service = backend();
  const source = "Élise Marot signe. Hugo Valin relit. Les parties valident. Nina Ravel transmet.";
  const span = (value: string) => {
    const start = new TextEncoder().encode(source.slice(0, source.indexOf(value))).length;
    return { start, end: start + new TextEncoder().encode(value).length };
  };
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text: source,
    entities: [
      { ...span("Élise Marot"), index: 0, group: 0, pseudonym: "Lucie Colin", category: "person", source: "model" },
      { ...span("Hugo Valin"), index: 1, group: 1, pseudonym: "Jules Morel", category: "person", source: "model" },
      { ...span("Les parties"), index: 2, group: 2, pseudonym: "Atelier Boréal", category: "organization", source: "model" },
    ],
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
  const by = (name: string | RegExp) => map.getByRole("button", {name});
  fireEvent.mouseEnter(by(/^Hugo Valin/));
  expect(map.getByText("Hugo Valin", { selector: "mark" })).toBeTruthy();
  fireEvent.click(by("Épingler"));
  fireEvent.click(by(/^Hugo Valin/));
  fireEvent.click(by(/^Lucie Colin/));
  expect(by("Lucie Colin").closest(".identity-map-group")?.querySelectorAll(".identity-map-mention")).toHaveLength(2);
  fireEvent.click(by("Annuler l’action"));
  expect(by("Jules Morel").closest(".identity-map-group")?.querySelectorAll(".identity-map-mention")).toHaveLength(1);
  fireEvent.click(by("Rétablir l’action"));
  expect(by("Lucie Colin").closest(".identity-map-group")?.querySelectorAll(".identity-map-mention")).toHaveLength(2);
  const falsePositive = by(/^Les parties/).closest("li")!;
  fireEvent.click(within(falsePositive).getByRole("button", { name: "Écarter le faux positif : Les parties" }));
  expect(map.queryByRole("button", { name: /^Les parties/ })).toBeNull();
  fireEvent.change(map.getByLabelText("Filtrer"), { target: { value: "excluded" } });
  fireEvent.click(by("Réintégrer : Les parties"));
  fireEvent.change(map.getByLabelText("Filtrer"), { target: { value: "all" } });
  fireEvent.click(by("Écarter le faux positif : Les parties"));
  fireEvent.click(by("Ajouter une mention"));
  fireEvent.change(map.getByLabelText("Texte à retrouver"), { target: { value: "Nina Ravel" } });
  fireEvent.click(by(/Ajouter ·.*Nina Ravel/));
  const manual = span("Nina Ravel");
  fireEvent.click(button("Exporter le TXT"));
  await screen.findByText("Fichier TXT exporté.");
  expect(service.approve).toHaveBeenCalledExactlyOnceWith(selection, draft.token, {
    excluded: [2],
    added: [{ ...manual, category: "person" }],
    mapping: [
      { span: span("Hugo Valin"), target: { kind: "existing", group: 0 } },
      { span: manual, target: { kind: "new", anchor: manual } },
    ],
  });
});

it("opens the graph first, supports inline aliases, and cannot dismiss a required privacy decision there", async () => {
  const service = backend();
  const person = "Alice Monval";
  const source = `${person} signe. Référence à vérifier : 5555 5555 5555 4445.`;
  const start = new TextEncoder().encode(source.slice(0, source.indexOf("5555"))).length;
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text: source,
    entities: [{ index: 0, start: 0, end: person.length, group: 0, pseudonym: "Lucie Colin", category: "person", source: "model" }],
    identifierReviews: [{ start, end: start + 19, reason: "identifier", category: "credit_card", candidates: [] }],
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
  expect(screen.getByText("1 décision restante")).toBeTruthy();
  expect(button("Exporter le TXT").disabled).toBe(true);
  expect(map.getByRole("button", { name: /^5555 5555 5555 4445/ })).toBeTruthy();
  expect(map.getByText("À décider", { selector: "strong" })).toBeTruthy();
  fireEvent.click(map.getByRole("button", { name: "Modifier le pseudonyme : Lucie Colin" }));
  fireEvent.change(map.getByRole("textbox", { name: "Nouveau pseudonyme" }), { target: { value: "Thaïs Rivecourt" } });
  fireEvent.click(map.getByRole("button", { name: "Valider" }));
  expect(map.getByText("Thaïs Rivecourt", { selector: "strong" })).toBeTruthy();
  expect(screen.getByText("1 décision restante")).toBeTruthy();
  fireEvent.click(map.getByRole("button", { name: "Générer un autre pseudonyme : Thaïs Rivecourt" }));
  expect(map.getByText("Nouveau pseudonyme à l’export", { selector: "strong" })).toBeTruthy();
  fireEvent.click(map.getByRole("button", { name: "Annuler l’action" }));
  fireEvent.click(button("Décisions (1)"));
  fireEvent.click(button("Remplacer cette valeur"));
  fireEvent.click(button("Exporter le TXT"));
  await screen.findByText("Fichier TXT exporté.");
  const anchor = { start: 0, end: person.length };
  expect(service.approve).toHaveBeenCalledExactlyOnceWith(selection, draft.token, {
    excluded: [], added: [], decisions: [{ action: "substitute" }],
    mapping: [{ span: anchor, target: { kind: "replacement", anchor, generation: 1, alias: "Thaïs Rivecourt" } }],
  });
});

it("draws one SVG connection per occurrence and marks compatible drop zones", async () => {
  const service = backend();
  const names = ["Alice Monval", "Marc Valin", "Atelier Boréal"] as const;
  const source = names.join("\n");
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text: source,
    entities: names.map((value, index) => {
      const start = new TextEncoder().encode(source.slice(0, source.indexOf(value))).length;
      return { index, start, end: start + new TextEncoder().encode(value).length, group: index,
        pseudonym: ["Léa Colin", "Jules Morel", "Groupe des Lisières"][index],
        category: index === 2 ? "organization" : "person", source: "model" };
    }),
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const graph = await screen.findByRole("region", { name: "Carte des identités" });
  const map = within(graph);
  const mark = map.getByRole("button", { name: /^Marc Valin/ });
  const person = map.getByRole("button", { name: /^Léa Colin/ }).closest(".identity-map-target")!;
  const organization = map.getByRole("button", { name: /^Groupe des Lisières/ }).closest(".identity-map-target")!;
  const data = new Map<string, string>();
  const dataTransfer = { setData: (key: string, value: string) => data.set(key, value),
    getData: (key: string) => data.get(key), get types() { return [...data.keys()]; } };
  fireEvent.dragStart(mark, { dataTransfer });
  expect(person.classList.contains("identity-drop-ready")).toBe(true);
  expect(organization.classList.contains("identity-drop-ready")).toBe(false);
  fireEvent.dragOver(person, { dataTransfer });
  expect(person.classList.contains("identity-drop-active")).toBe(true);
  fireEvent.drop(person, { dataTransfer });
  const group = map.getByRole("button", { name: "Léa Colin" }).closest(".identity-map-group")!;
  expect(group.querySelectorAll(".identity-map-connector svg path")).toHaveLength(3); // two occurrence curves and one arrowhead
  expect(map.getByText(/3 substitutions actives/)).toBeTruthy();
  fireEvent.mouseEnter(map.getByRole("button", { name: /^Marc Valin/ }));
  expect(group.classList.contains("identity-map-muted")).toBe(false);
  expect(organization.closest(".identity-map-group")!.classList.contains("identity-map-muted")).toBe(true);
});

it("creates an identity from an unassociated mention without leaving the unified workspace", async () => {
  const service = backend();
  const raw = "GABARIT";
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text: raw, entities: [],
    identifierReviews: [{ start: 0, end: raw.length, category: "person", reason: "ambiguous_identity", candidates: [] }],
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const graph = await screen.findByRole("region", { name: "Carte des identités" });
  const map = within(graph);
  const source = screen.getByLabelText("Texte original du document");
  expect(button("Exporter le TXT").disabled).toBe(true);
  fireEvent.click(map.getByRole("button", { name: /^GABARIT/ }));
  expect(source.querySelector("mark")?.classList.contains("source-mention-active")).toBe(true);
  fireEvent.click(map.getByRole("button", { name: "Nouvelle identité" }));
  expect(map.getByText("Nouvelle identité · GABARIT", { selector: "strong" })).toBeTruthy();
  expect(screen.getByText("0 décisions restantes")).toBeTruthy();
  fireEvent.click(button("Exporter le TXT"));
  await screen.findByText("Fichier TXT exporté.");
  const span = { start: 0, end: raw.length };
  expect(service.approve).toHaveBeenCalledExactlyOnceWith(selection, draft.token, {
    excluded: [], added: [], decisions: [{ action: "separate" }], mapping: [{ span, target: { kind: "new", anchor: span } }],
  });
});

it("folds identical mentions only inside their own identity and can target one occurrence", async () => {
  const service = backend();
  const raw = "MARTEL valide. MARTEL signe. MARTEL est absent.";
  const occurrences = [...raw.matchAll(/MARTEL/g)];
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text: raw, entities: occurrences.map((match, index) => ({
      index, start: match.index, end: match.index + 6, category: "person", source: "model",
      group: index < 2 ? 0 : 1, pseudonym: index < 2 ? "Sarah Lenoir" : "Jade Vanel",
    })),
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const graph = within(await screen.findByRole("region", { name: "Carte des identités" }));
  expect(graph.getByText(/3 substitutions actives/)).toBeTruthy();
  expect(graph.getAllByRole("button", { name: /^MARTEL.*Auto/ })).toHaveLength(2);
  fireEvent.click(graph.getByRole("button", { name: "MARTEL : 2 occurrences" }));
  expect(graph.getAllByRole("button", { name: /^MARTEL.*Auto/ })).toHaveLength(3);
  fireEvent.click(graph.getAllByRole("button", { name: /^MARTEL.*Auto/ })[1]);
  fireEvent.click(graph.getByRole("button", { name: /^Jade Vanel/ }));
  fireEvent.click(button("Exporter le TXT"));
  await screen.findByText("Fichier TXT exporté.");
  const at = occurrences[1].index;
  expect(service.approve).toHaveBeenCalledExactlyOnceWith(selection, draft.token, {
    excluded: [], added: [], mapping: [{ span: { start: at, end: at + 6 }, target: { kind: "existing", group: 1 } }],
  });
});

it("shows a real generated alias immediately after selecting GABARIT and pins it through Markdown approval", async () => {
  const service = backend();
  const review = { ...draft, text: "📎  GABARIT \r\n", format: "pdf" as const, ocrReviewed: true, entities: [] };
  service.suggestMappingAlias = vi.fn().mockResolvedValue({ alias: "Nina Delmas", rendered: "NINA-DELMAS" });
  vi.mocked(service.pickDocument).mockResolvedValue(reviewResult(review));
  vi.mocked(service.approve).mockResolvedValue({
    token: review.token, filename: "fixture.anon.txt", substitutions: 1, text: "📎  NINA-DELMAS \r\n",
  });
  vi.mocked(service.exportFile).mockResolvedValue({ ...published, format: "pdf", outputFormat: "md" });
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const source = await screen.findByLabelText("Texte original du document");
  const range = document.createRange();
  range.setStart(source.firstChild!, 2);
  range.setEnd(source.firstChild!, 12);
  window.getSelection()!.removeAllRanges();
  window.getSelection()!.addRange(range);
  fireEvent.mouseUp(source);
  const popup = await screen.findByRole("form", { name: "Ajouter cette mention" });
  // Default generated identity must retain the saved range even when the OS
  // clears its selection while interacting with the popup.
  window.getSelection()!.removeAllRanges();
  fireEvent.click(within(popup).getByRole("button", { name: "Ajouter cette mention" }));
  await screen.findByText("NINA-DELMAS", {selector: "strong"});
  const bytes = { start: 6, end: 13 };
  expect(service.suggestMappingAlias).toHaveBeenCalledExactlyOnceWith(selection, review.token, bytes, "person", []);
  expect(within(screen.getByRole("region", { name: "Carte des identités" })).getByText(/1 substitutions actives/)).toBeTruthy();
  fireEvent.click(button("Exporter en Markdown"));
  await screen.findByText("Fichier Markdown exporté.");
  expect(service.approve).toHaveBeenCalledWith(selection, review.token, {
    added: [{ ...bytes, category: "person" }], excluded: [],
    mapping: [{ span: bytes, target: { kind: "replacement", anchor: bytes, generation: 1, alias: "Nina Delmas" } }],
  });
  expect(service.exportFile).toHaveBeenCalledWith(selection, review.token, "fixture.anon.md");
});

it("keeps the selection open and reports a native alias error where the Add action takes place", async () => {
  const service = backend();
  service.suggestMappingAlias = vi.fn().mockRejectedValue("stale_revision");
  vi.mocked(service.pickDocument).mockResolvedValue(reviewResult({ ...draft, text: "GABARIT", entities: [] }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const source = await screen.findByLabelText("Texte original du document");
  const range = document.createRange();
  range.selectNodeContents(source);
  window.getSelection()!.removeAllRanges();
  window.getSelection()!.addRange(range);
  fireEvent.mouseUp(source);
  const form = await screen.findByRole("form", { name: "Ajouter cette mention" });
  fireEvent.click(within(form).getByRole("button", { name: "Ajouter cette mention" }));
  expect(await within(form).findByRole("alert")).toBeTruthy();
  expect(within(form).getByText("GABARIT")).toBeTruthy();
  expect(service.approve).not.toHaveBeenCalled();
});

it("resolves several ambiguities from the map without requiring a recommended identity or reopening their questions", async () => {
  const service = backend();
  service.suggestGroupAlias = vi.fn(async () => ({ alias: "Unice Valombre", rendered: "Unice Valombre" }));
  const values = ["Noé Brumel", "Léo Brumel", "M. Brumel", "N. Brumel", "Jeune Brumel"];
  const text = values.join("\n");
  const spans = values.map(value => {
    const start = new TextEncoder().encode(text.slice(0, text.indexOf(value))).length;
    return { start, end: start + new TextEncoder().encode(value).length, category: "person" as const };
  });
  const targets = ["Adrien Hivernal", "Bastien Clerval"];
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text,
    groupedReview: [{ id: 1, kind: "person", vetoes: [], members: spans.slice(2, 4).map(span => ({ span, vetoes: [] })) }],
    entities: spans.slice(0, 2).map((span, i) => ({ ...span, index: i, source: "model", group: i, pseudonym: targets[i] })),
    identifierReviews: spans.slice(2).map(span => ({
      ...span, reason: "ambiguous_identity",
      candidates: [{ id: 1, original: values[1], pseudonym: targets[1], saved: false, compatible: true }],
    })),
  }));
  service.prepareReview = vi.fn(async (_scope: CaseReview["selection"], _token: string, edits: ReviewEdits) => ({
    prepared: { stamp: "direct", replacements: [
      ...spans.slice(0, 2).map((span, i) => ({ ...span, replacement: targets[i] })),
      ...(edits.mapping ?? []).map(edit => ({ ...edit.span, category: "person", replacement: "Hivernal" } as const)),
    ] },
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
  await map.findByText("Adrien Hivernal");
  expect(screen.queryByText("Identités candidates")).toBeNull();
  expect(service.suggestGroupAlias).not.toHaveBeenCalled();
  const picks = [2, 3].map(i => {
    const { start, end } = spans[i];
    return (screen.getByRole("region", { name: "Carte des identités" })
      .querySelector(`[data-mention-key="${start}:${end}"]`) as HTMLButtonElement);
  });
  fireEvent.click(picks[0]);
  fireEvent.click(picks[1], { ctrlKey: true });
  expect(map.queryByRole("region", { name: "À qui appartient ce passage ?" })).toBeNull();
  fireEvent.click(map.getByRole("button", { name: "Associer à une autre identité" }));
  fireEvent.change(map.getByLabelText("Rechercher une identité"), { target: { value: "Noe" } });
  fireEvent.click(map.getByRole("button", { name: /Noé Brumel.*Adrien Hivernal/ }));
  await waitFor(() => {
    const last = vi.mocked(service.prepareReview!).mock.lastCall?.[2];
    expect(last?.decisions).toEqual([{ action: "separate" }, { action: "separate" }, { action: "automatic" }]);
    expect(last?.mapping).toEqual(spans.slice(2, 4).map(({ start, end }) => ({
      span: { start, end }, target: { kind: "existing", group: 0 },
    })));
  });
  expect(map.queryByRole("button", { name: "Suggestions facultatives" })).toBeNull();
  expect(button("Exporter le TXT").disabled).toBe(true);
  expect(service.approve).not.toHaveBeenCalled();
});

it("creates an identity for just one selected short name and can re-attach it immediately after undo", async () => {
  const service = backend();
  const text = "Solène Quermel signe. Quermel précise. Maud Quermel écrit. Quermel reçoit.";
  const span = (value: string, last = false) => {
    const index = last ? text.lastIndexOf(value) : text.indexOf(value);
    const start = new TextEncoder().encode(text.slice(0, index)).length;
    return { start, end: start + new TextEncoder().encode(value).length, category: "person" as const };
  };
  const full = [span("Solène Quermel"), span("Maud Quermel")];
  const short = [
    { ...span("Quermel précise"), end: span("Quermel précise").start + "Quermel".length },
    span("Quermel", true),
  ];
  const aliases = ["Micheline Durand", "Françoise Rivet"];
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text, detectionEngine: "nemo",
    entities: full.map((value, i) => ({ ...value, index: i, group: i, source: "model", pseudonym: aliases[i] })),
    identifierReviews: short.map(value => ({ ...value, reason: "ambiguous_identity", candidates: [] })),
  }));
  service.prepareReview = vi.fn(async (_scope: CaseReview["selection"], _token: string, edits: ReviewEdits) => ({
    prepared: { stamp: "undo-scope", replacements: [
      ...full.map((value, i) => ({ ...value, replacement: aliases[i] })),
      ...(edits.mapping ?? []).map(edit => ({
        ...edit.span, category: "person" as const,
        replacement: edit.target.kind === "existing" ? aliases[edit.target.group] : "Agnès Ardent",
      })),
    ] },
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const graph = await screen.findByRole("region", { name: "Carte des identités" });
  const map = within(graph);
  await map.findByText(aliases[0]);
  const mention = (i: number) => graph.querySelector<HTMLButtonElement>(
    '[data-mention-key="' + short[i].start + ':' + short[i].end + '"]')!;
  const edits = () => vi.mocked(service.prepareReview!).mock.lastCall?.[2];
  fireEvent.click(mention(0));
  fireEvent.click(map.getByRole("button", { name: "Nouvelle identité" }));
  await waitFor(() => expect(edits()?.mapping).toEqual([
    { span: { start: short[0].start, end: short[0].end }, target: { kind: "new", anchor: { start: short[0].start, end: short[0].end } } },
  ]));
  expect(mention(1).closest("[data-export-state]")?.getAttribute("data-export-state")).toBe("pending");

  // A transient selection and a picker opened after the edit must not survive undo.
  fireEvent.click(mention(1));
  fireEvent.click(map.getByRole("button", { name: "Associer à une autre identité" }));
  fireEvent.change(map.getByLabelText("Rechercher une identité"), { target: { value: "non affiché" } });
  fireEvent.click(map.getByRole("button", { name: "Annuler l’action" }));
  expect(map.queryByLabelText("Rechercher une identité")).toBeNull();
  expect(mention(1).getAttribute("aria-pressed")).toBe("false");
  await waitFor(() => expect(edits()?.mapping ?? []).toHaveLength(0));
  expect(mention(0).closest("[data-export-state]")?.getAttribute("data-export-state")).toBe("pending");

  fireEvent.click(mention(0));
  expect(mention(0).getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(map.getByRole("button", { name: "Associer à une autre identité" }));
  fireEvent.click(map.getByRole("button", { name: /Solène Quermel.*Micheline Durand/ }));
  await waitFor(() => expect(edits()?.mapping).toEqual([
    { span: { start: short[0].start, end: short[0].end }, target: { kind: "existing", group: 0 } },
  ]));
  expect(mention(1).closest("[data-export-state]")?.getAttribute("data-export-state")).toBe("pending");
  expect(button("Exporter le TXT").disabled).toBe(true);
});

it("shares selection across text and a filtered map, and blocks export after alias removal until undo", async () => {
  const service = backend();
  const text = "MARTEL valide. MARTEL signe. MARTEL attend.";
  const spans = [...text.matchAll(/MARTEL/g)].map((hit, index) => ({
    index, start: hit.index, end: hit.index + 6, category: "person" as const, source: "model" as const,
    group: index < 2 ? 0 : 1, pseudonym: index < 2 ? "Sarah Lenoir" : "Jade Vanel",
  }));
  service.prepareReview = vi.fn(async (_scope: CaseReview["selection"], _token: string, edits: ReviewEdits) => ({
    prepared: { stamp: "visible", replacements: spans
      .filter(span => !edits.unassigned?.some(item => item.start === span.start && item.end === span.end))
      .map(({ start, end, category, pseudonym }) => ({ start, end, category, replacement: pseudonym })) },
  }));
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({ ...draft, text, entities: spans }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const graph = within(await screen.findByRole("region", { name: "Carte des identités" }));
  await graph.findByText("Sarah Lenoir");
  const source = screen.getByLabelText("Texte original du document");
  fireEvent.change(graph.getByLabelText("Rechercher une mention"), { target: { value: "absente" } });
  fireEvent.click(source.querySelectorAll("mark")[1]);
  const second = screen.getByRole("region", { name: "Carte des identités" })
    .querySelector<HTMLButtonElement>('[data-mention-key="' + spans[1].start + ':' + spans[1].end + '"]')!;
  expect(second.getAttribute("aria-pressed")).toBe("true");
  fireEvent.change(graph.getByLabelText("Rechercher une mention"), { target: { value: "" } });
  fireEvent.click(graph.getByRole("button", { name: "Supprimer l’alias : Sarah Lenoir" }));
  await waitFor(() => {
    expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].unassigned)
      .toEqual(spans.slice(0, 2).map(({ start, end }) => ({ start, end })));
  });
  expect(graph.queryByRole("button", { name: "Sarah Lenoir" })).toBeNull();
  expect(graph.getByText(/2 non associées/)).toBeTruthy();
  expect(button("Exporter le TXT").disabled).toBe(true);
  expect(service.approve).not.toHaveBeenCalled();
  fireEvent.click(graph.getByRole("button", { name: "Annuler l’action" }));
  await graph.findByText("Sarah Lenoir");
  expect(button("Exporter le TXT").disabled).toBe(false);
});

it("masks only the attribution ambiguities marked eligible by Rust", async () => {
  const service = backend();
  const text = "MARTEL\nROCHE\n5555 5555 5555 4445";
  const reviews = [
    { start: 0, end: 6, category: "person", reason: "identity_conflict", canMaskAmbiguousPerson: true },
    { start: 7, end: 12, category: "person", reason: "ambiguous_identity", canMaskAmbiguousPerson: false },
    { start: 13, end: 32, category: "credit_card", reason: "identifier" },
  ] as const;
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text, entities: [], identifierReviews: reviews.map(item => ({ ...item, candidates: [] })),
  }));
  service.prepareReview = vi.fn(async (_scope: CaseReview["selection"], _token: string, edits: ReviewEdits) => ({
    prepared: { stamp: "neutral", replacements: edits.decisions?.[0].action === "mask_ambiguous_person"
      ? [{ start: 0, end: 6, category: "person" as const, replacement: "[IDENTITE_A_VERIFIER_TEST]" }] : [] },
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
  fireEvent.click(map.getByRole("button", { name: "Masquer les identités ambiguës (1)" }));
  await map.findByText("[IDENTITE_A_VERIFIER_TEST]");
  expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].decisions).toEqual([
    { action: "mask_ambiguous_person" }, { action: "automatic" }, { action: "automatic" },
  ]);
  expect(button("Exporter le TXT").disabled).toBe(true);
  expect(service.approve).not.toHaveBeenCalled();
});

it("treats a full selected name as one guarded UTF-8 substitution instead of adding it over its fragments", async () => {
  const service = backend();
  const text = "Élise Hélène Marot";
  const spans = text.split(" ").map((word, index) => {
    const start = new TextEncoder().encode(text.slice(0, text.indexOf(word))).length;
    return { index, start, end: start + new TextEncoder().encode(word).length, source: "model" as const,
      category: "person" as const, group: index, pseudonym: ["Sarah", "Jeanne", "Lenoir"][index] };
  });
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({ ...draft, text, entities: spans }));
  service.prepareReview = vi.fn(async (_scope: CaseReview["selection"], _token: string, edits: ReviewEdits) => ({
    prepared: { stamp: "merge", replacements: edits.merged?.map(({ start, end, category }) => ({
      start, end, category, replacement: "Sarah Lenoir",
    })) ?? [] },
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const source = await screen.findByLabelText("Texte original du document");
  const range = document.createRange();
  range.selectNodeContents(source);
  window.getSelection()!.removeAllRanges();
  window.getSelection()!.addRange(range);
  fireEvent.mouseUp(source);
  const popup = await screen.findByRole("form", { name: "Ajouter cette mention" });
  fireEvent.click(within(popup).getByRole("button", { name: "Ajouter cette mention" }));
  const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
  await map.findByText("Sarah Lenoir");
  const edits = vi.mocked(service.prepareReview!).mock.lastCall?.[2];
  expect(edits?.added).toEqual([]);
  expect(edits?.merged).toEqual([{ start: 0, end: new TextEncoder().encode(text).length,
    category: "person", fragments: spans.map(({ start, end }) => ({ start, end })) }]);
  expect(source.querySelectorAll("mark")).toHaveLength(1);
});

it("opens a decision from its status and excludes only a Rust-qualified false positive", async () => {
  const service = backend();
  const role = "Juge aux affaires familiales";
  const text = role + "\nDURAND\nLEROY";
  const roleSpan = { start: 0, end: role.length, category: "person" as const };
  const last = text.lastIndexOf("LEROY");
  service.prepareReview = vi.fn(async () => ({
    prepared: { stamp: "review", replacements: [{ start: last, end: last + 5, category: "person" as const, replacement: "BOREL" }] },
  }));
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text,
    entities: [{ index: 0, start: last, end: last + 5, category: "person", source: "model", group: 0, pseudonym: "BOREL" }],
    identifierReviews: [
      { ...roleSpan, reason: "ambiguous_identity", candidates: [], canExcludeAsFalsePositive: true, canReclassifyIdentity: true },
      { start: role.length + 1, end: last - 1, category: "person", reason: "identity_conflict", candidates: [], canMaskAmbiguousPerson: true },
    ],
  }));
  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
  const triggers = map.getAllByRole("button", { name: "À décider" });
  fireEvent.click(triggers[0]);
  const menu = within(map.getByRole("group", { name: "Décision pour cette mention" }));
  expect(menu.getByRole("combobox", { name: "Modifier la catégorie" })).toBeTruthy();
  expect(menu.queryByRole("button", { name: "Masquer sans attribuer d’identité" })).toBeNull();
  fireEvent.click(menu.getByRole("button", { name: "Écarter le faux positif" }));
  await waitFor(() => expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].decisions).toEqual([
    { action: "exclude_false_positive" }, { action: "automatic" },
  ]));
  const unresolved = map.getByRole("button", { name: "À décider" });
  fireEvent.click(unresolved);
  const next = within(map.getByRole("group", { name: "Décision pour cette mention" }));
  expect(next.queryByRole("button", { name: "Écarter le faux positif" })).toBeNull();
  expect(next.getByRole("button", { name: "Masquer sans attribuer d’identité" })).toBeTruthy();
  expect(button("Exporter le TXT").disabled).toBe(true);
  expect(service.approve).not.toHaveBeenCalled();
});

it("shows optional local advice without choosing an action or authorizing export", async () => {
  const service = backend();
  const surface = "Juge aux affaires familiales";
  const span = { start: 0, end: surface.length };
  vi.mocked(service.modelStatus).mockResolvedValue({
    state: "ready", ocr: { state: "ready" },
    contextual: { contextual_enabled: true, automatic_downloads: false, runtime_available: true, cache: { state: "ready" } },
  });
  service.assistance = {
    start: vi.fn(async () => 55),
    poll: vi.fn(async (): Promise<AssistanceUpdate> => ({ status: "complete", progress: {
      eligible: 37, examined: 31, abstentions: 2, invalid: 1, unexamined: 6, cancelled: false,
    }, suggestions: [{ span, sensitivity: "not_sensitive", category: null, suggestion: "keep" }] })),
    cancel: vi.fn(async () => {}),
  };
  service.prepareReview = vi.fn(async () => ({ prepared: { stamp: "review", replacements: [] } }));
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
    ...draft, text: surface, entities: [],
    identifierReviews: [
      { ...span, category: "person", reason: "ambiguous_identity", candidates: [], canExcludeAsFalsePositive: true },
    ],
  }));

  await openFirst(service);
  fireEvent.click(button(/Choisir un document/));
  const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
  fireEvent.click(map.getByRole("button", { name: "À décider" }));
  fireEvent.change(await map.findByRole("spinbutton", { name: /Lots maximum/ }), { target: { value: "35" } });
  fireEvent.click(await map.findByRole("button", { name: "Solliciter l’avis local" }));
  expect(await map.findByText(/Avis local, à vérifier : conserver/)).toBeTruthy();
  expect(service.assistance.start).toHaveBeenCalledWith(selection, draft.token, "validator", 35);
  expect(map.getByText(/31 \/ 37 occurrences.*6 non examinées/)).toBeTruthy();
  expect(map.getByRole("button", { name: "À décider" })).toBeTruthy();
  expect(button("Exporter le TXT").disabled).toBe(true);
  expect(service.approve).not.toHaveBeenCalled();
});

it("runs augmentation after the deterministic review opens and lets a reviewer add only an exact acknowledged span", async () => {
  const service = backend();
  const candidate = "Élise Brumal";
  const prefix = draft.text + "\n";
  const start = new TextEncoder().encode(prefix).length;
  const end = start + new TextEncoder().encode(candidate).length;
  let finish!: (value: AssistanceUpdate) => void;
  vi.mocked(service.modelStatus).mockResolvedValue({
    state: "ready", ocr: { state: "ready" },
    contextual: { contextual_enabled: false, augmentation_enabled: true, automatic_downloads: false, runtime_available: true, cache: { state: "ready" } },
  });
  const held = new Promise<AssistanceUpdate>(resolve => { finish = resolve; });
  service.assistance = {
    start: vi.fn(async () => 12),
    poll: vi.fn<NonNullable<CaseBackend["assistance"]>["poll"]>()
      .mockResolvedValueOnce({ status: "running", progress: { totalWindows: 50, examinedWindows: 27,
        failedWindows: 1, unexaminedWindows: 23, coveredBytes: start, sourceBytes: end, cancelled: false } })
      .mockImplementation(() => held),
    cancel: vi.fn(async () => {}),
  };
  service.prepareReview = vi.fn(async () => ({ prepared: { stamp: "review", replacements: [] } }));
  vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({ ...draft, text: prefix + candidate }));

  await openFirst(service);
  expect(service.assistance.start).not.toHaveBeenCalled();
  fireEvent.click(button(/Choisir un document/));
  await screen.findByRole("region", { name: "Carte des identités" });
  fireEvent.click(await screen.findByText(/Pistes du modèle local à vérifier/));
  expect(await screen.findByText(/27 \/ 50 examinées/)).toBeTruthy();
  expect(service.assistance.start).toHaveBeenCalledWith(selection, draft.token, "augmentation");
  expect(screen.queryByRole("button", { name: "Voir et vérifier" })).toBeNull();
  expect(service.approve).not.toHaveBeenCalled();

  await act(async () => finish({ status: "complete", progress: { totalWindows: 50, examinedWindows: 48, failedWindows: 1,
    unexaminedWindows: 2, coveredBytes: start, sourceBytes: end, cancelled: false },
    augmentation: { suggestions: [
      { span: { start, end }, category: "person" },
      { span: { start: 5, end: 13 }, category: "person" },
      { span: { start: start + 1, end }, category: "person" },
    ], windowLimitReached: true, unavailable: true, withheldConflicts: 0 },
  }));
  expect(await screen.findByText(/couverture partielle/)).toBeTruthy();
  expect(screen.getByText(/le document n’a pas été entièrement parcouru/)).toBeTruthy();
  expect(screen.getByText(candidate, { selector: "bdi" })).toBeTruthy();
  expect(screen.getByText(/Ligne 3/)).toBeTruthy();
  expect(screen.getByText(/Aucune substitution n’a été ajoutée/)).toBeTruthy();
  expect(screen.getAllByRole("button", { name: "Voir et vérifier" })).toHaveLength(1);
  fireEvent.click(button("Voir et vérifier"));
  const choice = within(await screen.findByRole("form", { name: "Ajouter cette mention" }));
  expect(choice.getByText(candidate)).toBeTruthy();
  expect(screen.getByText(candidate, { selector: "mark[data-local-suggestion]" })).toBeTruthy();
  expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].added ?? []).toEqual([]);
  fireEvent.click(choice.getByRole("button", { name: "Ajouter cette mention" }));
  await waitFor(() => expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].added).toEqual([{ start, end, category: "person" }]));
  expect(screen.getByRole("region", { name: "Carte des identités" })).toBeTruthy();
  expect(service.approve).not.toHaveBeenCalled();
});


describe("NeMo desktop entry", () => {
  function withEngine(service: CaseBackend, engine: "m8" | "nemo") {
    let preferences: ModelPreferences = {
      contextual_enabled: false, automatic_downloads: false, detection_engine: engine,
      nemo_profile: "reference", nemo_llm: "qwen_2_5_1_5b",
    };
    vi.mocked(service.modelStatus).mockImplementation(async () => ({
      state: "ready", ocr: { state: "ready" }, nemo: { state: "ready" },
      contextual: { cache: { state: "ready" }, runtime_available: true, ...preferences },
    }));
    service.setModelPreferences = vi.fn(async next => { preferences = next; });
  }

  it("uses M8 by default and persists the explicitly selected NeMo profile when other model settings change", async () => {
    const service = backend();
    withEngine(service, "m8");
    await openFirst(service);
    fireEvent.click(button("Réglages"));
    const engine = await screen.findByLabelText<HTMLSelectElement>("Moteur utilisé pour les prochains documents");
    expect(engine.value).toBe("m8");
    expect(screen.queryByLabelText("Profil NeMo")).toBeNull();
    expect(screen.queryByLabelText("Profil de génération NeMo")).toBeNull();

    fireEvent.change(engine, { target: { value: "nemo" } });
    const profile = await screen.findByLabelText<HTMLSelectElement>("Profil NeMo");
    expect(profile.value).toBe("reference");
    expect(screen.getByLabelText<HTMLSelectElement>("Modèle de langue NeMo").value).toBe("qwen_2_5_1_5b");

    fireEvent.change(profile, { target: { value: "legal_fr" } });
    await waitFor(() => expect(profile.value).toBe("legal_fr"));
    const generation = screen.getByLabelText<HTMLSelectElement>("Profil de génération NeMo");
    expect(generation.value).toBe("reference");
    fireEvent.change(generation, { target: { value: "qwen_compact" } });
    await waitFor(() => expect(generation.value).toBe("qwen_compact"));
    await waitFor(() => expect(service.setModelPreferences).toHaveBeenLastCalledWith(expect.objectContaining({
      automatic_downloads: false, detection_engine: "nemo", nemo_profile: "legal_fr", nemo_llm: "qwen_2_5_1_5b",
      nemo_prompt_profile: "qwen_compact",
    })));
    expect(service.downloadModels).not.toHaveBeenCalled();
    fireEvent.change(generation, { target: { value: "reference" } });
    await waitFor(() => expect(generation.value).toBe("reference"));
  });

  it("shows scoped NeMo progress and never opens a prior review after an incomplete analysis", async () => {
    const service = backend();
    withEngine(service, "nemo");
    let fail!: (error: unknown) => void;
    vi.mocked(service.pickDocument).mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    act(() => progress({
      selection, importId: 7, stage: "nemo_validate", completed: 2, total: 3,
      backend: "cuda", retries: 1, retryReason: "duplicate_validation_aliases", elapsedMs: 65_000,
    }));
    const bar = await screen.findByRole<HTMLProgressElement>("progressbar", { name: "Chargement du document…" });
    expect(bar.max).toBe(100);
    expect(bar.value).toBe(60);
    const status = bar.closest<HTMLElement>(".reading-progress")!;
    expect(status.textContent).toBe("Chargement du document… 60\u00a0% · 1 min 5 sAnnuler");

    // Another reading and an older one are ignored.
    act(() => progress({ selection: secondView.selection, importId: 9, stage: "nemo_augment", completed: 1, total: 1 }));
    act(() => progress({ selection, importId: 6, stage: "nemo_augment", completed: 1, total: 1 }));
    expect(bar.value).toBe(60);
    // A smaller batch or a stage without a count does not move the figure back.
    act(() => progress({ selection, importId: 7, stage: "nemo_validate", completed: 1, total: 12 }));
    expect(bar.value).toBe(60);
    act(() => progress({ selection, importId: 7, stage: "nemo_augment" }));
    expect(bar.value).toBe(60);
    act(() => progress({ selection, importId: 7, stage: "nemo", completed: 1, total: 1 }));
    expect(bar.value).toBe(95);
    expect(screen.queryByRole("main", { name: "Vérifier le document" })).toBeNull();

    act(() => fail("nemo_analysis_incomplete"));
    expect(await screen.findByText(/Aucun export n’est possible pour cette analyse/)).toBeTruthy();
    expect(service.review).not.toHaveBeenCalled();
    expect(service.approve).not.toHaveBeenCalled();
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it.each([
    ["post_detection", "regex_timed_out", "Contrôles après la détection", "délai des règles locales dépassé"],
    ["mapping", "independent_rule_review_pending", "Conversion des mentions", "une règle indépendante attend elle-même une décision"],
    ["mapping", "independent_rule_unverified", "Conversion des mentions", "la règle indépendante ne garantit pas un masque obligatoire"],
    ["mapping", "independent_rule_guard_anchor", "Conversion des mentions", "le regroupement pourrait retirer une protection ailleurs dans le document"],
    ["mapping", "independent_rule_preserved_content", "Conversion des mentions", "le chevauchement touche une zone réservée à la conservation"],
    ["mapping", "independent_rule_unsafe_boundary", "Conversion des mentions", "la découpe ne garantit pas une restauration exacte"],
  ])("shows a local NeMo diagnosis (%s, %s) without opening another review", async (phase, reason, title, explanation) => {
    const service = backend();
    // Even a stale frontend preference cannot turn a typed native failure into a review.
    vi.mocked(service.pickDocument).mockRejectedValueOnce({
      nemo_failure: {
        phase, reason,
        progress: { phase: "detection", completed: 12, total: 12, retries: 0 },
        raw_error: "secret@example.invalid",
      },
    });
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const diagnostic = await screen.findByText(new RegExp(`${title}.*${explanation}.*12/12`));
    expect(diagnostic.textContent).toContain(`[${reason}]`);
    expect(diagnostic.textContent).toContain("Aucun export n’est possible");
    expect(screen.queryByText(/secret@example.invalid/)).toBeNull();
    expect(service.review).not.toHaveBeenCalled();
    expect(service.approve).not.toHaveBeenCalled();
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("cancels the exact NeMo import without exposing review or export", async () => {
    const service = backend();
    withEngine(service, "nemo");
    let fail!: (error: unknown) => void;
    vi.mocked(service.pickDocument).mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    act(() => progress({ selection, importId: 11, stage: "nemo_augment" }));
    const pending = await screen.findByRole("progressbar", { name: "Chargement du document…" });
    expect(pending.hasAttribute("value")).toBe(false);
    fireEvent.click(button("Annuler"));
    await waitFor(() => expect(service.cancelImport).toHaveBeenCalledWith(selection, 11));
    await screen.findByRole("progressbar", { name: "Annulation en cours…" });
    act(() => fail("import_cancelled"));
    expect(await screen.findByText("Import annulé.")).toBeTruthy();
    expect(service.review).not.toHaveBeenCalled();
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("cancels a NeMo analysis of approved OCR text without losing the user’s corrections", async () => {
    const service = backend();
    withEngine(service, "nemo");
    let fail!: (error: unknown) => void;
    service.approveOcrReview = vi.fn(() => new Promise<CaseReview>((_, reject) => { fail = reject; }));
    vi.mocked(service.pickDocument).mockResolvedValueOnce(ocrResult({
      sessionId: 6, pageVersion: 1, page: 0, pageCount: 1, image: "AA==", coverage: "needs_review",
      lines: [{ text: "Texte synthétique", bounds: [0.1, 0.1, 0.8, 0.2] }],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const ocr = within(await screen.findByRole("region", { name: "Vérifier le texte du document" }));
    const editor = ocr.getByRole<HTMLTextAreaElement>("textbox", { name: "Texte reconnu" });
    fireEvent.change(editor, { target: { value: "Texte synthétique corrigé" } });
    fireEvent.click(button("Pseudonymiser le document"));
    await waitFor(() => expect(service.approveOcrReview).toHaveBeenCalled());
    // The bar names each step, from the pages read again before the analysis.
    act(() => progress({ selection, importId: 17, stage: "ocr", completed: 3, total: 40 }));
    expect(await screen.findByRole("progressbar", { name: "Relecture des pages\u00a0: 4 sur 40" })).toBeTruthy();
    act(() => progress({ selection, importId: 17, stage: "nemo" }));
    expect(screen.getByRole("progressbar", { name: "Chargement du modèle…" })).toBeTruthy();
    act(() => progress({ selection, importId: 17, stage: "nemo_detect" }));
    expect(screen.getByRole("progressbar", { name: "Détection des noms…" })).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Annuler" }));
    await waitFor(() => expect(service.cancelImport).toHaveBeenCalledWith(selection, 17));
    act(() => fail("import_cancelled"));
    expect(await screen.findByText("Analyse annulée. Vos corrections sont conservées.")).toBeTruthy();
    expect(editor.value).toBe("Texte synthétique corrigé");
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("labels a completed NeMo review with its profile and does not open a second M8 assistance path", async () => {
    const service = backend();
    withEngine(service, "nemo");
    service.assistance = { start: vi.fn(), poll: vi.fn(), cancel: vi.fn() };
    vi.mocked(service.pickDocument).mockResolvedValueOnce(reviewResult({
      ...draft, detectionEngine: "nemo", nemoProfile: "legal_fr",
      nemoMapping: {
        nativeEntities: 1075, preservedByProfile: 1, coveredByIndependentRule: 2,
        partialIndependentConflicts: 3, neutralFragmentsToReview: 5,
      },
      entities: [{ index: 0, start: 5, end: 13, category: "sensitive_data", source: "model" }],
    }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    expect(await screen.findByText(/Moteur NeMo-compatible · Profil juridique français/)).toBeTruthy();
    expect(screen.getByText(/3 chevauchement\(s\).*5 portion\(s\) en revue obligatoire/)).toBeTruthy();
    expect(screen.queryByText(/Pistes du modèle local à vérifier/)).toBeNull();
    expect(service.assistance.start).not.toHaveBeenCalled();
    expect(service.approve).not.toHaveBeenCalled();
  });
});

describe("Rust-proposed identity groups in the production review map", () => {
  const name = "Édith Verna";
  const sample = ["a signé", "a confirmé", "a répondu"].map(action => name + " " + action + ".").join("\r\n");
  const spans = Array.from(sample.matchAll(/Édith Verna/g), result => {
    const start = new TextEncoder().encode(sample.slice(0, result.index)).length;
    return { start, end: start + new TextEncoder().encode(name).length };
  });
  const groupedDraft: CaseReview = {
    ...draft, token: "group-review-token", detectionEngine: "nemo", text: sample, entities: [],
    identifierReviews: spans.map(span => ({ ...span, category: "person", reason: "ambiguous_identity", candidates: [] })),
    groupedReview: [{ id: 8, kind: "person", vetoes: [], members: spans.map(span => ({ span, vetoes: [] })) }],
  };

  async function setup(current = groupedDraft) {
    const service = backend();
    vi.mocked(service.pickDocument).mockResolvedValue(reviewResult(current));
    service.prepareReview = vi.fn(async (_selection, _token, edits: ReviewEdits) => ({
      prepared: { stamp: "fictive-preparation", replacements: (edits.mapping ?? []).map(edit =>
        ({ ...edit.span, category: "person" as const, replacement: "Agnès Martin" })) },
    }));
    service.suggestGroupAlias = vi.fn(async () => ({ alias: "Agnès Martin", rendered: "Agnès Martin" }));
    if (current.nemoProfile === "experimental_s2") service.saveReviewDiagnostic = vi.fn(async () => true);
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await screen.findByRole("main", { name: "Vérifier le document" });
    return { service, map: within(screen.getByRole("region", { name: "Carte des identités" })) };
  }

  it("uses the current case token, links only selected members in one update, and undoes both", async () => {
    const { service, map } = await setup();
    expect(map.getByText(/1 groupe à vérifier.*3 mentions dans ces groupes.*0 mentions sans groupe utilisable/)).toBeTruthy();
    expect(screen.getByText("Décisions restantes (estimation prudente) : 1")).toBeTruthy();
    expect(screen.getByText("Mentions détectées dans le plan : 3")).toBeTruthy();
    expect(screen.getByText("Mentions sans groupe utilisable : 0")).toBeTruthy();
    fireEvent.click(map.getByRole("button", { name: /^Groupe à vérifier/ }));
    const proposal = within(map.getByRole("article"));
    expect(proposal.getAllByRole("blockquote")).toHaveLength(3);
    await proposal.findByText("Agnès Martin");
    expect(service.suggestGroupAlias).toHaveBeenLastCalledWith(selection, groupedDraft.token, 8, spans, false, [], undefined);
    expect(service.approve).not.toHaveBeenCalled();
    fireEvent.click(proposal.getAllByRole("checkbox")[2]);
    await proposal.findByText("Agnès Martin");
    fireEvent.click(proposal.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
    const target = { kind: "replacement", anchor: spans[0], generation: 1, alias: "Agnès Martin" };
    await waitFor(() => expect(service.prepareReview).toHaveBeenLastCalledWith(selection, groupedDraft.token, {
      excluded: [], added: [],
      mapping: spans.slice(0, 2).map(span => ({ span, target })),
      decisions: [{ action: "separate" }, { action: "separate" }, { action: "automatic" }],
    }));
    expect(service.suggestGroupAlias).toHaveBeenLastCalledWith(selection, groupedDraft.token, 8, spans.slice(0, 2), false, [], "Agnès Martin");
    expect(map.getByRole("button", { name: /À décider \(1\)/ })).toBeTruthy();
    expect(screen.getByText("Mentions sans groupe utilisable : 1")).toBeTruthy();
    expect(service.exportFile).not.toHaveBeenCalled();
    fireEvent.click(map.getByRole("button", { name: "Annuler l’action" }));
    expect(map.getByRole("button", { name: /À décider \(3\)/ })).toBeTruthy();
    expect(screen.getByText("Mentions sans groupe utilisable : 0")).toBeTruthy();
    await waitFor(() => expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].mapping).toBeUndefined());
  });

  it("starts explicit selection empty, excludes a vetoed member and applies nothing when Rust rejects confirmation", async () => {
    const group = groupedDraft.groupedReview![0];
    const { service, map } = await setup({ ...groupedDraft, groupedReview: [{
      ...group, explicitSelection: true,
      members: group.members.map((member, index) => index === 2 ? { ...member, vetoes: ["UnresolvedFamilyRole"] } : member),
    }] });
    fireEvent.click(map.getByRole("button", { name: /^Groupe à vérifier/ }));
    const proposal = within(map.getByRole("article"));
    const members = proposal.getAllByRole<HTMLInputElement>("checkbox");
    expect(screen.getByText("Propositions à sélectionner : 1 · concurrentes : 0")).toBeTruthy();
    expect(screen.getByText("Décisions (borne basse si les groupes sont acceptés) : 2")).toBeTruthy();
    expect(screen.getByText("Décisions restantes (estimation prudente) : 3")).toBeTruthy();
    expect(members.every(member => !member.checked)).toBe(true);
    expect(members[2].disabled).toBe(true);
    expect(proposal.getByText("Relation familiale non résolue")).toBeTruthy();
    expect(service.suggestGroupAlias).not.toHaveBeenCalled();

    fireEvent.click(members[0]); fireEvent.click(members[1]);
    fireEvent.click(proposal.getByRole("button", { name: "Voir le pseudonyme proposé" }));
    await proposal.findByText("Agnès Martin");
    vi.mocked(service.suggestGroupAlias!).mockRejectedValueOnce("review_expired");
    fireEvent.click(proposal.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
    await proposal.findByRole("alert");
    expect(map.getByRole("button", { name: /À décider \(3\)/ })).toBeTruthy();
    expect(service.exportFile).not.toHaveBeenCalled();
    expect(vi.mocked(service.prepareReview!).mock.calls.every(([, , edit]) => !edit.mapping?.length)).toBe(true);
  });

  it("keeps the two numeric counters the Windows probe reads when one group member is answered", async () => {
    const { map } = await setup({ ...groupedDraft, nemoProfile: "experimental_s2", nemoLlmEnabled: false });
    const counts = () => Array.from(document.querySelector(".review-counts")!.children,
      node => Number.parseInt(node.textContent!, 10)).slice(0, 2);
    const [active, remaining] = counts();
    expect([active, remaining]).toEqual([0, 3]);
    const estimate = "Décisions restantes (estimation prudente) : 1";
    expect(screen.getByText(estimate)).toBeTruthy();
    fireEvent.click(button("Décisions (3)"));
    fireEvent.click(map.getByRole("button", { name: "Créer une nouvelle identité" }));
    await waitFor(() => expect(counts()).toEqual([1, 2]));
    // Two members of the group remain: one collective gesture is still the estimate.
    expect(screen.getByText(estimate)).toBeTruthy();
  });

  it("reconciles an incompatible category with renderer and aggregate export", async () => {
    const group = groupedDraft.groupedReview![0];
    const { service, map } = await setup({
      ...groupedDraft,
      nemoProfile: "experimental_s2", nemoLlmEnabled: false,
      groupedReview: [{ ...group, kind: "organization" }],
    });
    expect(map.queryByRole("button", { name: /^Groupe à vérifier/ })).toBeNull();
    expect(screen.getByText("Décisions restantes (estimation prudente) : 3")).toBeTruthy();
    expect(screen.getByText("Couvertes par un groupe utilisable (sélection incluse, sans doublon) : 0 / 3")).toBeTruthy();
    expect(service.suggestGroupAlias).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Exporter le diagnostic JSON" }));
    expect(service.saveReviewDiagnostic).toHaveBeenCalledExactlyOnceWith(selection, groupedDraft.token, false,
      expect.objectContaining({ proposedDistinct: 3, coveredDistinct: 0, notCoveredDistinct: 3,
        exclusive: [0, 0, 0, 3, 0], uiReasons: [0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0] }));
    expect(await screen.findByText("Diagnostic enregistré.")).toBeTruthy();
  });

  it("offers multiple compatible holders as an explicit per-occurrence decision", async () => {
    const candidates = [
      { id: 1, original: "Édith Verna", pseudonym: "Agnès Martin", saved: false, compatible: true },
      { id: 2, original: "Édith Verna-Lume", pseudonym: "Hélène Colomb", saved: false, compatible: true },
      { id: 3, original: "Édith Verrin", pseudonym: "Élodie Moreau", saved: false, compatible: false },
    ];
    const { service, map } = await setup({
      ...groupedDraft, groupedReview: [],
      identifierReviews: groupedDraft.identifierReviews!.map(review => ({ ...review, candidates })),
    });
    const first = map.getAllByRole("button").find(button => button.hasAttribute("data-decision-key"))!;
    fireEvent.click(first);
    expect(screen.getByText(/Plusieurs titulaires possibles/)).toBeTruthy();
    // The Windows probes look for both kinds of action inside this one element.
    expect(document.querySelectorAll("#review-inline-decision")).toHaveLength(1);
    const inline = within(document.getElementById("review-inline-decision")!);
    for (const name of [/Associer à une identité existante/, /Créer une nouvelle identité/, /Créer une identité distincte/]) {
      expect(inline.getByRole("button", { name })).toBeTruthy();
    }
    expect(map.queryByRole("button", { name: /Associer les .* occurrences/ })).toBeNull();
    expect(map.getByRole("button", { name: /Associer à Édith Verrin/ })).toHaveProperty("disabled", true);
    expect(map.getByRole("button", { name: /Associer à Édith Verna-Lume/ }).getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(map.getByRole("button", { name: /Associer à Édith Verna-Lume/ }));
    await waitFor(() => {
      const decisions = vi.mocked(service.prepareReview!).mock.lastCall?.[2].decisions;
      expect(decisions?.filter(decision => decision.action === "link")).toEqual([{ action: "link", candidate: 1 }]);
      expect(decisions?.filter(decision => decision.action === "automatic")).toHaveLength(2);
    });
    expect(service.approve).not.toHaveBeenCalled();
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  const candidateText = "Mme Édith Verna a signé. Madame Verna confirme. Verna répond. Verna conteste.";
  const candidateSpans = Array.from(candidateText.matchAll(/Verna/g), hit => {
    const start = new TextEncoder().encode(candidateText.slice(0, hit.index)).length;
    return { start, end: start + 5 };
  });
  const heldBy = { id: 2, original: "Édith Verna", pseudonym: "Agnès Martin", saved: false, compatible: true, individualOnly: true };
  const existingGroup = (id: number, indices: number[]): NonNullable<CaseReview["groupedReview"]>[number] => ({
    id, kind: "person", titledSurname: true, vetoes: [],
    members: indices.map(index => ({ span: candidateSpans[index], vetoes: [], candidate: 0 })),
  });
  const iterativeDraft: CaseReview = {
    ...groupedDraft, token: "iterative-token", text: candidateText, groupedReview: [],
    identifierReviews: candidateSpans.map(span => ({
      ...span, category: "person", reason: "ambiguous_identity", candidates: [heldBy],
    })),
  };

  async function setupIterative() {
    const service = backend();
    vi.mocked(service.pickDocument).mockResolvedValue(reviewResult(iterativeDraft));
    service.prepareReview = vi.fn(async (_selection, _token, edits: ReviewEdits) => {
      const confirmed = (edits.decisions ?? []).flatMap((decision, index) => decision.action === "link" ? [index] : []);
      const firstGroup = existingGroup(30, [0, 1]);
      // Reusing the ID in a new revision must not reuse the previous preview or selection.
      const nextGroup = existingGroup(30, [2, 3]);
      return { prepared: { stamp: "fictive-iteration-" + confirmed.join(","),
        groupedReview: confirmed.length === 0 ? [firstGroup] : confirmed.length === 2 ? [nextGroup] : [],
        replacements: confirmed.map(index => ({
          ...candidateSpans[index], category: "person" as const, replacement: "Martin",
        })) } };
    });
    service.confirmCandidateGroup = vi.fn(async (_selection, _token, _id, spans: typeof candidateSpans) =>
      spans.map(span => ({ span, candidate: 0 })));
    service.suggestGroupAlias = vi.fn(async () => ({ alias: "Agnès Martin", rendered: "Agnès Martin" }));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await screen.findByRole("main", { name: "Vérifier le document" });
    return { service, map: within(screen.getByRole("region", { name: "Carte des identités" })) };
  }

  it("confirms two Rust groups in succession, refreshes after undo, and never generates a fresh alias", async () => {
    const { service, map } = await setupIterative();
    fireEvent.click(await map.findByRole("button", { name: /^Groupe à vérifier/ }));
    expect(map.getByText("Rattacher au pseudonyme existant :")).toBeTruthy();
    fireEvent.click(map.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
    await waitFor(() => expect(service.confirmCandidateGroup).toHaveBeenLastCalledWith(selection, iterativeDraft.token, 30,
      candidateSpans.slice(0, 2), expect.objectContaining({ decisions: Array(4).fill({ action: "automatic" }) })));
    const second = await map.findByRole("button", { name: /^Groupe à vérifier/ });
    expect(second.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(second);
    fireEvent.click(map.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
    await waitFor(() => expect(service.confirmCandidateGroup).toHaveBeenLastCalledWith(selection, iterativeDraft.token, 30,
      candidateSpans.slice(2), expect.objectContaining({ decisions: [
        { action: "link", candidate: 0 }, { action: "link", candidate: 0 }, { action: "automatic" }, { action: "automatic" },
      ] })));
    await waitFor(() => expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].decisions)
      .toEqual(Array(4).fill({ action: "link", candidate: 0 })));
    expect(service.suggestGroupAlias).not.toHaveBeenCalled();
    expect(service.approve).not.toHaveBeenCalled();
    expect(service.exportFile).not.toHaveBeenCalled();
    fireEvent.click(map.getByRole("button", { name: "Annuler l’action" }));
    expect((await map.findByRole("button", { name: /^Groupe à vérifier/ })).getAttribute("aria-expanded")).toBe("false");
    expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].decisions?.filter(d => d.action === "link")).toHaveLength(2);
  });

  it("records nothing when the bridge returns a different candidate and cannot export on that reply", async () => {
    const { service, map } = await setupIterative();
    vi.mocked(service.confirmCandidateGroup!).mockResolvedValueOnce([
      { span: candidateSpans[0], candidate: 2 }, { span: candidateSpans[1], candidate: 0 },
    ]);
    fireEvent.click(await map.findByRole("button", { name: /^Groupe à vérifier/ }));
    fireEvent.click(map.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
    expect(await map.findByRole("alert")).toBeTruthy();
    expect(map.getByRole("button", { name: /À décider \(4\)/ })).toBeTruthy();
    expect(map.getByRole("button", { name: "Annuler l’action" })).toHaveProperty("disabled", true);
    expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].decisions?.some(d => d.action === "link")).toBe(false);
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  const newAnchorTarget: MappingTarget = { kind: "replacement", anchor: spans[0], generation: 1, alias: "Agnès Martin" };
  const draftIdentity: CaseReview = { ...groupedDraft, token: "draft-identity-iteration",
    groupedReview: [{ ...groupedDraft.groupedReview![0], members: groupedDraft.groupedReview![0].members.slice(0, 2) }] };

  async function setupDraftIdentity() {
    const service = backend();
    vi.mocked(service.pickDocument).mockResolvedValue(reviewResult(draftIdentity));
    service.prepareReview = vi.fn(async (_selection, _token, edits: ReviewEdits) => {
      const confirmedLinks = [...(edits.mapping ?? []), ...(edits.iterationProofs ?? [])];
      return { prepared: {
        stamp: JSON.stringify(confirmedLinks), groupedReview: !edits.mapping?.length ? draftIdentity.groupedReview
          : !edits.iterationProofs?.length && edits.mapping[0].target.kind === "replacement"
            && edits.mapping[0].target.alias === "Agnès Martin" ? [{
              id: 33, kind: "person" as const, vetoes: [], draftTarget: edits.mapping[0].target, explicitSelection: true,
              members: [{ span: spans[2], vetoes: [] }],
            }, {
              id: 34, kind: "person" as const, vetoes: ["RetainedExplicitDraftAnchor"],
              members: [{ span: spans[2], vetoes: [] }, { span: spans[1], vetoes: [] }],
            }] : [],
        replacements: confirmedLinks.map(({ span, target }) =>
          ({ ...span, category: "person" as const, replacement: target.kind === "replacement" ? target.alias ?? "Agnès Martin" : "Agnès Martin" })),
      } };
    });
    service.suggestGroupAlias = vi.fn(async () => ({ alias: "Agnès Martin", rendered: "Agnès Martin" }));
    service.confirmDraftIdentityGroup = vi.fn(async (_selection, _token, _id, selected: typeof spans) =>
      selected.map(span => ({ span, target: newAnchorTarget })));
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    const map = within(await screen.findByRole("region", { name: "Carte des identités" }));
    // The first preparation re-keys the proposal cards: a card opened before it
    // lands closes again, so wait until it is applied.
    await waitFor(() => expect(service.prepareReview).toHaveBeenCalled());
    await act(async () => { await vi.mocked(service.prepareReview!).mock.results[0].value; });
    fireEvent.click(await map.findByRole("button", { name: /^Groupe à vérifier/ }));
    await map.findByText("Agnès Martin");
    fireEvent.click(map.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
    const continuation = await map.findByRole("button", { name: /Groupe à vérifier · 1 occurrence/ });
    expect(map.getAllByRole("button", { name: /^Groupe à vérifier/ })).toHaveLength(1);
    fireEvent.click(continuation);
    const include = map.getByRole<HTMLInputElement>("checkbox", { name: "Inclure cette occurrence" });
    expect(include.checked).toBe(false);
    expect(map.queryByRole("button", { name: "Confirmer les occurrences sélectionnées" })).toBeNull();
    fireEvent.click(include);
    return { service, map };
  }

  it("links a singleton to the separately proved draft anchor, clears its proof after an alias edit, and restores it on undo", async () => {
    const { service, map } = await setupDraftIdentity();
    expect(map.getByText("Rattacher au pseudonyme existant :")).toBeTruthy();
    fireEvent.click(map.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
    await waitFor(() => expect(service.confirmDraftIdentityGroup).toHaveBeenLastCalledWith(selection, draftIdentity.token, 33,
      [spans[2]], expect.objectContaining({ mapping: spans.slice(0, 2).map(span => ({ span, target: newAnchorTarget })) })));
    const proof = { span: spans[2], target: newAnchorTarget };
    await waitFor(() => expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2]).toMatchObject({
      mapping: spans.slice(0, 2).map(span => ({ span, target: newAnchorTarget })),
      decisions: Array(3).fill({ action: "separate" }),
      iterationProofs: [proof],
    }));
    expect(service.approve).not.toHaveBeenCalled();
    expect(service.exportFile).not.toHaveBeenCalled();
    fireEvent.click(await map.findByRole("button", { name: "Modifier le pseudonyme : Agnès Martin" }));
    fireEvent.change(map.getByRole("textbox", { name: "Nouveau pseudonyme" }), { target: { value: "Léa Dumas" } });
    fireEvent.click(map.getByRole("button", { name: "Valider" }));
    await waitFor(() => {
      const edits = vi.mocked(service.prepareReview!).mock.lastCall?.[2];
      expect(edits?.iterationProofs).toBeUndefined();
      expect(edits?.decisions?.[2]).toEqual({ action: "automatic" });
      expect(edits?.mapping).toHaveLength(2);
      expect(edits?.mapping?.[0].target).toMatchObject({ alias: "Léa Dumas" });
    });
    fireEvent.click(map.getByRole("button", { name: "Annuler l’action" }));
    await waitFor(() => expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].iterationProofs).toEqual([proof]));
  });

  it("refuses a different draft alias even when the response uses the proposed anchor and span", async () => {
    const { service, map } = await setupDraftIdentity();
    vi.mocked(service.confirmDraftIdentityGroup!).mockResolvedValueOnce([{
      span: spans[2], target: { kind: "replacement", anchor: spans[0], generation: 1, alias: "Léa Dumas" },
    }]);
    fireEvent.click(map.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
    expect(await map.findByRole("alert")).toBeTruthy();
    expect(map.getByRole("button", { name: /À décider \(1\)/ })).toBeTruthy();
    expect(vi.mocked(service.prepareReview!).mock.lastCall?.[2].iterationProofs).toBeUndefined();
    expect(service.exportFile).not.toHaveBeenCalled();
  });

  it("reports competing proposal mentions once and never proposes a globally-vetoed group", async () => {
    const group = groupedDraft.groupedReview![0];
    const { service, map } = await setup({ ...groupedDraft, groupedReview: [
      group,
      { ...group, id: 9, members: group.members.slice(1) },
      { ...group, id: 10, vetoes: ["ExplicitCoordination"] },
    ] });
    expect(map.getByText(/2 groupes à vérifier.*3 mentions dans ces groupes.*0 mentions sans groupe utilisable/)).toBeTruthy();
    expect(screen.getByText("En attente : jamais proposées en groupe : 0")).toBeTruthy();
    expect(screen.getByText("Décisions restantes (estimation prudente) : 3")).toBeTruthy();
    expect(screen.getByText("Mentions sans groupe utilisable : 0")).toBeTruthy();
    const card = map.getAllByRole("article").find(item => item.getAttribute("data-identity-group") === "10")!;
    expect(card).toBeTruthy();
    fireEvent.click(within(card).getByRole("button", { name: /^Groupe à vérifier/ }));
    expect(within(card).getAllByRole<HTMLInputElement>("checkbox").every(control => control.disabled)).toBe(true);
    expect(service.suggestGroupAlias).not.toHaveBeenCalled();
  });
});

describe("names review", () => {
  const source = "Zorvane signe la note.";
  const written = { start: 0, end: 7 };
  const zorvane = { key: "zorvane", original: "Zorvane", pseudonym: "Belcour", role: "surname" as const,
    occurrences: [written], parts: [written], attachedAutomatically: false };
  const names = (status: "ask" | "auto") => ({ names: [{ ...zorvane, status }], candidates: [], revision: status });
  const review: CaseReview = { token: "noms-1", filename: "note.txt", text: source, selection,
    revisionId: first.activeRevision, entities: [], names: names("ask") };

  it("answers, prepares and publishes through the same native calls", async () => {
    const service = backend();
    service.pickDocument = vi.fn().mockResolvedValue(reviewResult(review));
    service.decideNames = vi.fn(async (_selection, _token, _revision, nameDecisions) =>
      ({ review: { ...review, names: names("auto"), nameDecisions }, decisions: [], droppedDecisions: 0 }));
    service.prepareReview = vi.fn(async () => ({ prepared: { stamp: "n".repeat(64),
      replacements: [{ ...written, category: "person" as const, replacement: "Belcour" }] } }));
    await openFirst(service);
    fireEvent.click(button("Choisir un document"));
    fireEvent.click(await screen.findByRole("button", { name: "Cacher" }));
    await waitFor(() => expect(button("Enregistrer la copie").getAttribute("aria-disabled")).toBe("false"));
    const decisions = [{ action: "is_name", key: "zorvane" }];
    expect(service.decideNames).toHaveBeenCalledWith(selection, "noms-1", "ask", decisions, []);
    fireEvent.click(button("Enregistrer la copie"));
    await waitFor(() => expect(service.exportFile).toHaveBeenCalledWith(selection, draft.token, "synthétique.anon.txt"));
    expect(service.approve).toHaveBeenCalledWith(selection, "noms-1",
      { excluded: [], added: [], nameDecisions: decisions }, "n".repeat(64));
    expect(await screen.findByText("Fichier TXT exporté.")).toBeTruthy();
  });

  it("abandons the review through the native side", async () => {
    const service = backend();
    service.pickDocument = vi.fn().mockResolvedValue(reviewResult(review));
    await openFirst(service);
    fireEvent.click(button("Choisir un document"));
    fireEvent.click(await screen.findByRole("button", { name: "Abandonner la vérification" }));
    await waitFor(() => expect(service.cancel).toHaveBeenCalledWith(selection, "noms-1"));
    expect(await screen.findByText("Revue annulée.")).toBeTruthy();
  });
});

describe("Document Word à rétablir", () => {
  const restored: ImportedDocument = { kind: "restore", restore: {
    token: 3, name: "réponse.docx", values: [{ value: "Camille Exemple", count: 1 }],
    doubts: [], untreated: [], remaining: [], conflicts: 0,
  } };

  it("demande quoi faire d’un document importé qui porte des noms de remplacement", async () => {
    const service = backend();
    service.pickDocument = vi.fn().mockResolvedValue({ kind: "held", token: 3 });
    service.openHeldWord = vi.fn().mockResolvedValue(restored);
    service.pickWordRestore = vi.fn();
    service.saveWordRestore = vi.fn();
    service.revealWordRestore = vi.fn();
    service.setWordDrop = vi.fn().mockResolvedValue(undefined);
    await openFirst(service);
    fireEvent.click(button(/Choisir un document/));
    await screen.findByText("Ce document contient des noms de remplacement de ce dossier.");
    expect(button("Anonymiser comme un nouveau document")).toBeTruthy();
    fireEvent.click(within(screen.getByRole("region", { name: "Document déjà pseudonymisé" }))
      .getByRole("button", { name: "Retrouver les vrais noms" }));
    await screen.findByRole("heading", { name: "réponse.docx" });
    expect(service.openHeldWord).toHaveBeenCalledWith(selection, 3, true);
    await waitFor(() => expect(service.setWordDrop).toHaveBeenLastCalledWith(selection, true));
  });

  it("montre le résultat d’un document déposé et l’oublie avec le dossier", async () => {
    const service = backend();
    service.pickWordRestore = vi.fn();
    service.saveWordRestore = vi.fn();
    service.revealWordRestore = vi.fn();
    await openFirst(service);
    act(() => drop({ status: "started", selection }));
    act(() => drop({ status: "finished", selection, result: { Ok: restored } }));
    await screen.findByRole("heading", { name: "réponse.docx" });
    fireEvent.click(screen.getByRole("button", { name: second.name }));
    await screen.findByRole("heading", { name: second.name });
    goTo("restauration");
    expect(screen.queryByRole("heading", { name: "réponse.docx" })).toBeNull();
  });
});
