import { MODELS_CHANGED, RECORDING_SCREEN, REVIEW_OPENED } from "./audio/events";
import { readingShare } from "./lib/reading";
import { isNemoFailure } from "./lib/nemoDiagnostic";
import { useCallback, useEffect, useEffectEvent, useRef, useState, type ReactNode } from "react";
import { AlertTriangle, ArrowRight, Clipboard, FileUp, FolderOpen, LoaderCircle } from "lucide-react";
import { NamesReview } from "./components/names/NamesReview";
import { OcrPreview } from "./components/OcrPreview";
import { ModelPreparation, ModelTools } from "./components/ModelTools";
import { ModelInstallation } from "./components/ModelInstallation";
import { ThemeChoice } from "./components/ThemeChoice";
import { UpdateBanner, UpdateSettings } from "./components/Update";
import { useUpdate } from "./hooks/useUpdate";
import { ReadingProgress, type ReadingProgressProps } from "./components/ReadingProgress";
import { CaseHistory, publishedDocuments, exportedFiles } from "./components/CaseHistory";
import { ConfirmCaseSwitch } from "./components/ConfirmCaseSwitch";
import { ConfirmDelete } from "./components/ConfirmDelete";
import { ReviewWorkspace } from "./components/ReviewWorkspace";
import { reviewStrings, type ReviewLanguage } from "./components/reviewStrings";
import { Sidebar } from "./components/Sidebar";
import { ConfirmLeaveMessage } from "./components/message/ConfirmLeaveMessage";
import { MessageWorkspace, newMessage } from "./components/message/MessageWorkspace";
import { textesMessage } from "./lib/textesMessage";
import { NAMES_BUILD } from "./lib/build";
import { WordRestore, type WordActions } from "./components/WordRestore";
import { useRestoration } from "./hooks/useRestoration";
import { textes } from "./lib/textes";
import { textesRevue } from "./lib/textesRevue";
import { categoryOf } from "./review/model";
import { messageFor } from "./lib/backend";
import type {
  ApprovedReview, BackendInfo, CaseBackend, CaseDropEvent, CaseReview, CaseSelection,
  CaseStartup, FrontendGroupProjection, NameAction, CaseSummary, CaseView, ImportedDocument, ImportProgress, ModelKind, ModelPreferences, ModelStatus, OcrApprovalPage, OcrPreviewPage, PreparedReview, ReviewConflict, ReviewEdits, WordResult,
} from "./types/workspace";

/** `correct` is the copy just saved, when its review can be reopened. */
type Notice = { text: string; error?: boolean; correct?: string; install?: string };
/** A file which is absent or wrong: installing puts it back. */
const MODEL_ERRORS = ["model_missing", "nemo_model_missing", "ocr_model_missing", "model_invalid", "ocr_model_invalid"];
type Page = "case" | "message" | "restore" | "settings";
type CaseSwitch = { id: string | null; name: string | null };
type NameForm = { mode: "create" | "rename"; value: string };
type Work = "ocr" | "ocrApprove" | "storage" | "case" | "import" | "review" | "export" | "file" | "model";

function Feedback({ notice, onCorrect, onInstall, disabled }: {
  notice: Notice | null; onCorrect?: (id: string) => void; onInstall?: () => void; disabled?: boolean;
}) {
  const correct = notice?.correct;
  return notice && <p className={notice.error ? "feedback error" : "feedback"} role={notice.error ? "alert" : "status"}>
    {notice.text}
    {correct && onCorrect && <> <button type="button" className="button" disabled={disabled}
      onClick={() => onCorrect(correct)}>Corriger</button></>}
    {notice.install && <> <button type="button" className="button" disabled={disabled} onClick={onInstall}>{notice.install}</button></>}
  </p>;
}

function sameSelection(a: CaseSelection | undefined, b: CaseSelection) {
  return a?.caseId === b.caseId && a.generation === b.generation;
}

function expired(error: unknown) {
  return error === "stale_revision" || error === "source_changed" || error === "case_not_found"
    || error === "stale_selection" || error === "review_expired";
}

function sourceOffset(text: string, textareaOffset: number) {
  let index = 0;
  for (let units = 0; units < textareaOffset && index < text.length; units++) {
    index += text[index] === "\r" && text[index + 1] === "\n" ? 2 : 1;
  }
  return index;
}

export function CaseWorkspace({ backend, info, onLanguage }: {
  backend: CaseBackend;
  info: BackendInfo;
  /** For what is shown beside the workspace. */
  onLanguage?: (language: ReviewLanguage) => void;
}) {
  const [startup, setStartup] = useState<CaseStartup | null>(null);
  const [storageReady, setStorageReady] = useState(false);
  const [active, setActive] = useState<CaseView | null>(null);
  const selectionRef = useRef<CaseSelection | undefined>(undefined);
  const [work, setWork] = useState<Work | null>(null);
  const running = useRef(false);
  const [dropping, setDropping] = useState(false);
  const [importStage, setImportStage] = useState<ImportProgress & { percent?: number } | null>(null);
  const latestImportProgress = useRef<ImportProgress & { percent?: number } | null>(null);
  const completedImportId = useRef<number | null>(null);
  const [cancellingImport, setCancellingImport] = useState(false);
  const dropRunning = useRef(false);
  const [model, setModel] = useState<ModelStatus>({ state: "loading", ocr: { state: "loading" } });
  const [ocr, setOcr] = useState<OcrPreviewPage | null>(null);
  const [word, setWord] = useState<WordResult | null>(null);
  const [held, setHeld] = useState<number | null>(null);
  const [reviewRaster, setReviewRaster] = useState<{ token: string; image: string; page: number } | null>(null);
  const [page, setPage] = useState<Page>("case");
  const [installing, setInstalling] = useState(false);
  const [welcomeSkipped, setWelcomeSkipped] = useState(false);
  const main = useRef<HTMLElement>(null);
  const shownPage = useRef(page);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [nameForm, setNameForm] = useState<NameForm | null>(null);
  const [deleting, setDeleting] = useState<CaseSummary | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [caseSwitch, setCaseSwitch] = useState<CaseSwitch | null>(null);
  const [caseSwitchError, setCaseSwitchError] = useState<string | null>(null);
  const [draft, setDraft] = useState<CaseReview | null>(null);
  const [reviewError, setReviewError] = useState<unknown>(null);
  const [reviewLanguage, setReviewLanguage] = useState<ReviewLanguage>("fr");
  useEffect(() => onLanguage?.(reviewLanguage), [onLanguage, reviewLanguage]);
  const [reviewConflict, setReviewConflict] = useState<ReviewConflict | null>(null);
  const [approved, setApproved] = useState<ApprovedReview | null>(null);
  const [previewRequested, setPreviewRequested] = useState(true);
  const [directPublishing, setDirectPublishing] = useState(false);
  const [filename, setFilename] = useState("");
  const [exportCancelled, setExportCancelled] = useState(false);
  const [checks, setChecks] = useState<Record<string, string>>({});
  const blocked = Boolean(work || dropping);
  const caseSelectionBlocked = !storageReady || blocked || Boolean(deleting || caseSwitch);
  const caseNavigationBlocked = caseSelectionBlocked || Boolean(draft || ocr);
  const selection = active?.selection;
  const hasInterrupted = active?.documents.some(({ state }) => state === "pending" || state === "ready");
  // A message written and not copied is lost with its case.
  const unsavedMessage = useRef(false);
  const message = useRef(newMessage());
  const [leaveMessage, setLeaveMessage] = useState<(() => void) | null>(null);
  function markMessage(unsaved: boolean) {
    if (unsavedMessage.current === unsaved) return;
    unsavedMessage.current = unsaved;
    void backend.setMessageUnsaved?.(unsaved).catch(() => {});
  }

  const update = useUpdate(backend.update);
  const [recording, setRecording] = useState(false);
  useEffect(() => {
    const listener = (event: Event) => setRecording((event as CustomEvent<boolean>).detail);
    window.addEventListener(RECORDING_SCREEN, listener);
    return () => window.removeEventListener(RECORDING_SCREEN, listener);
  }, []);

  // The names version installs all of its models at once and offers no choice.
  const namesVersion = model.contextual?.s2_portable === true && model.contextual.namesDictionaryAvailable === true;
  const namesShown = NAMES_BUILD || namesVersion;

  function failure(error: unknown, fallback: string) {
    // Elsewhere this error sends the user to choose another engine: not here.
    if (namesVersion && error === "nemo_analysis_incomplete") {
      setNotice({ text: textes[reviewLanguage].models.analysis, error: true });
      return;
    }
    if (namesVersion && typeof error === "string" && MODEL_ERRORS.includes(error)) {
      const { missing, open } = textes[reviewLanguage].models;
      setNotice({ text: missing, error: true, install: open });
      return;
    }
    setNotice({ text: messageFor(error, fallback, true, reviewLanguage), error: true });
  }

  async function run(kind: Work, action: () => Promise<void>) {
    if (running.current || dropRunning.current) return;
    running.current = true;
    setWork(kind);
    setNotice(null);
    try {
      await action();
    } finally {
      running.current = false;
      setWork(null);
    }
  }

  function updateSummary(item: CaseSummary, first = false) {
    setStartup((current) => {
      if (!current) return current;
      const others = current.cases.filter(({ id }) => id !== item.id);
      if (first) return { ...current, cases: [item, ...others] };
      return { ...current, cases: current.cases.map((entry) => entry.id === item.id ? item : entry) };
    });
  }

  function setCase(view: CaseView | null) {
    selectionRef.current = view?.selection;
    setActive(view);
    message.current = newMessage();
    markMessage(false);
    setDraft(null);
    setOcr(null);
    setWord(null);
    setHeld(null);
    setApproved(null);
    setNameForm(null);
    setCaseSwitch(null);
    setCaseSwitchError(null);
    setPage("case");
    setChecks({});
    if (view) updateSummary(view.case, true);
  }

  async function refreshHistory(scope: CaseSelection) {
    const view = await backend.history(scope);
    if (!sameSelection(selectionRef.current, view.selection)) return;
    updateSummary(view.case);
    // Keep the scope identity stable for restoration while refreshing metadata.
    setActive({ ...view, selection: scope });
  }

  async function refreshAfter(scope: CaseSelection) {
    try {
      await refreshHistory(scope);
    } catch (error) {
      if (error === "case_not_found") {
        setCase(null);
        setStartup((current) => current && ({ ...current, cases: current.cases.filter(({ id }) => id !== scope.caseId) }));
      }
    }
  }

  async function initialize(recover: boolean) {
    await run("storage", async () => {
      try {
        const data = await backend.initialize(recover);
        setStartup(data);
        setStorageReady(true);
        if (selectionRef.current) {
          if (data.cases.some(({ id }) => id === selectionRef.current?.caseId)) await refreshHistory(selectionRef.current);
          else setCase(null);
        }
      } catch (error) {
        setStorageReady(false);
        failure(error, "Impossible d’ouvrir les dossiers locaux.");
      }
    });
  }

  const start = useEffectEvent(() => { void initialize(false); });
  useEffect(() => { start(); }, [backend]);

  function showImported(result: ImportedDocument, scope: CaseSelection) {
    if (!sameSelection(selectionRef.current, scope)) return;
    setHeld(null);
    if (result.kind === "restore") {
      setWord(result.restore);
      setPage("restore");
      return;
    }
    // A file dropped on the settings or the restoration comes back to the case.
    setPage("case");
    if (result.kind === "held") setHeld(result.token);
    else if (result.kind === "review") showReview(result.review);
    else {
      setNameForm(null);
      setPage("case");
      setOcr(result.page);
    }
  }

  useEffect(() => {
    if (!draft) setReviewRaster(null);
  }, [draft]);

  function showReview(review: CaseReview, raster?: OcrPreviewPage) {
    if (!sameSelection(selectionRef.current, review.selection)) return;
    setReviewError(null);
    setDraft(review);
    setReviewConflict(null);
    setReviewRaster(raster?.image ? { token: review.token, image: raster.image, page: raster.page } : null);
  }

  const showRecordingReview = useEffectEvent((event: Event) => {
    setPage("case");
    showReview((event as CustomEvent<CaseReview>).detail);
  });
  useEffect(() => {
    if (import.meta.env.VITE_AUDIO !== "1") return;
    const listener = (event: Event) => showRecordingReview(event);
    window.addEventListener(REVIEW_OPENED, listener);
    return () => window.removeEventListener(REVIEW_OPENED, listener);
  }, []);

  function finishImportProgress() {
    completedImportId.current = latestImportProgress.current?.importId ?? completedImportId.current;
    latestImportProgress.current = null;
    setImportStage(null);
    setCancellingImport(false);
  }

  const receiveDrop = useEffectEvent(async (event: CaseDropEvent) => {
    if (!sameSelection(selectionRef.current, event.selection)) return;
    if (event.status === "started") {
      dropRunning.current = true;
      setDropping(true);
      setImportStage(null);
      setCancellingImport(false);
      setNotice(null);
      return;
    }
    try {
      if ("Ok" in event.result) {
        showImported(event.result.Ok, event.selection);
      } else if (event.result.Err !== "review_pending" && !running.current) {
        if (event.result.Err === "import_cancelled") setNotice({ text: "Import annulé." });
        else failure(event.result.Err, "Impossible d’analyser le fichier déposé.");
      }
    } catch (error) {
      if (sameSelection(selectionRef.current, event.selection)) failure(error, "Impossible d’ouvrir la revue du fichier déposé.");
    } finally {
      if (sameSelection(selectionRef.current, event.selection)) {
        dropRunning.current = false;
        setDropping(false);
        finishImportProgress();
      }
    }
  });

  const listenerFailed = useEffectEvent(() => failure(undefined, "Le glisser-déposer natif est indisponible. Utilisez Parcourir."));
  useEffect(() => {
    let watching = true;
    const listener = backend.onDrop((event) => { if (watching) void receiveDrop(event); });
    void listener.catch(() => { if (watching) listenerFailed(); });
    return () => { watching = false; void listener.then((unlisten) => unlisten(), () => {}); };
  }, [backend]);

  const receiveImportProgress = useEffectEvent((event: ImportProgress) => {
    if (!sameSelection(selectionRef.current, event.selection) || (!running.current && !dropRunning.current)
      || (completedImportId.current !== null && event.importId <= completedImportId.current)
      || (latestImportProgress.current !== null && event.importId < latestImportProgress.current.importId)) return;
    const before = latestImportProgress.current?.importId === event.importId ? latestImportProgress.current.percent : undefined;
    const share = readingShare(event, model.contextual?.nemo_llm_enabled === true);
    // The percentage never goes back, and an unknown stage keeps the last one.
    const shown = share === undefined ? before : Math.max(share, before ?? 0);
    latestImportProgress.current = { ...event, percent: shown };
    setImportStage(latestImportProgress.current);
  });
  useEffect(() => {
    let watching = true;
    const subscription = backend.onImportProgress((event) => {
      if (watching) receiveImportProgress(event);
    });
    void subscription.catch(() => {});
    return () => { watching = false; void subscription.then((unlisten) => unlisten(), () => {}); };
  }, [backend]);

  async function cancelDocumentImport() {
    if (!selection || !importStage || cancellingImport) return;
    try {
      if (await backend.cancelImport(selection, importStage.importId)
        && latestImportProgress.current?.importId === importStage.importId
        && sameSelection(selectionRef.current, selection)) setCancellingImport(true);
    } catch (error) {
      failure(error, "Impossible d’annuler l’import.");
    }
  }

  // The recording screens install too, outside this one.
  const [modelsChanged, setModelsChanged] = useState(0);
  useEffect(() => {
    const read = () => setModelsChanged((count) => count + 1);
    window.addEventListener(MODELS_CHANGED, read);
    return () => window.removeEventListener(MODELS_CHANGED, read);
  }, []);
  const modelWorking = installing || work === "import" || work === "model" || work === "ocr" || work === "ocrApprove" || dropping;
  useEffect(() => {
    if (!storageReady) return;
    let watching = true;
    let timer: ReturnType<typeof setTimeout>;
    async function readModel() {
      try {
        const status = await backend.modelStatus();
        if (!watching) return;
        setModel(status);
        if (modelWorking || status.installation || [status, status.ocr, status.orientation, status.slanet, status.contextual?.cache, status.contextual?.qwen3_cache, status.nemo, status.transcription]
          .some((pack) => pack?.state === "loading" || pack?.state === "downloading")) {
          timer = setTimeout(readModel, 200);
        }
      } catch {
        if (watching) setModel({
          state: "failed", error: "model_initialization",
          ocr: { state: "failed", error: "ocr_preview_failed" },
        });
      }
    }
    void readModel();
    return () => { watching = false; clearTimeout(timer); };
  }, [backend, modelWorking, modelsChanged, storageReady, model.contextual?.automatic_downloads, model.contextual?.contextual_enabled, model.contextual?.augmentation_enabled, model.contextual?.provision_orientation, model.contextual?.provision_tables, model.contextual?.detection_engine, model.contextual?.nemo_llm, model.contextual?.nemo_llm_enabled]);

  async function open(id: string | null) {
    if (caseSelectionBlocked || id === selectionRef.current?.caseId) return;
    if (unsavedMessage.current) {
      setLeaveMessage(() => () => { markMessage(false); setPage("case"); void open(id); });
      return;
    }
    if (draft || ocr) {
      const target = id === null ? null : startup?.cases.find((item) => item.id === id);
      if (id !== null && !target) return;
      setCaseSwitchError(null);
      setCaseSwitch({ id, name: target?.name ?? null });
      return;
    }
    await run("case", async () => {
      try {
        setCase(await backend.open(id));
      } catch (error) {
        failure(error, "Impossible d’ouvrir ce dossier.");
      }
    });
  }

  async function discardAndSwitch() {
    if (!caseSwitch || !selection || !sameSelection(selectionRef.current, selection) || (!draft && !ocr)) return;
    await run("case", async () => {
      setCaseSwitchError(null);
      try {
        if (draft) await backend.cancel(draft.selection, draft.token);
        else if (ocr && backend.closeOcrPreview) await backend.closeOcrPreview(selection, ocr.sessionId);
        else throw "operation_unavailable";
      } catch {
        setCaseSwitchError("Impossible d’abandonner la vérification. Le dossier actuel reste ouvert.");
        return;
      }

      // The native review no longer exists, even if opening the target fails.
      // Never show a discarded review as if it could still be saved.
      setDraft(null);
      setApproved(null);
      setOcr(null);
      setReviewError(null);
      setReviewConflict(null);
      setFilename("");
      setExportCancelled(false);
      setCaseSwitch(null);
      try {
        setCase(await backend.open(caseSwitch.id));
      } catch {
        setNotice({ text: "La vérification a été abandonnée, mais le dossier demandé n’a pas pu être ouvert.", error: true });
      }
    });
  }

  async function saveName() {
    const form = nameForm;
    if (!form || caseNavigationBlocked) return;
    const value = form.value.trim();
    if (!value) return;
    await run("case", async () => {
      try {
        if (form.mode === "create") {
          setCase(await backend.create(value));
        } else if (selection) {
          const updated = await backend.rename(selection, value);
          updateSummary(updated);
          setActive((current) => current && { ...current, case: updated });
          setNameForm(null);
        }
      } catch (error) {
        failure(error, "Impossible d’enregistrer le nom du dossier.");
      }
    });
  }

  async function deleteConfirmed(item: CaseSummary) {
    await run("case", async () => {
      setDeleteError(null);
      try {
        await backend.delete(item.id);
        if (selectionRef.current?.caseId === item.id) setCase(null);
        setStartup((current) => current && ({ ...current, cases: current.cases.filter(({ id }) => id !== item.id) }));
        setDeleting(null);
        setNotice({ text: "Dossier supprimé. Les fichiers exportés sont conservés." });
      } catch (error) {
        setDeleteError(messageFor(error, "Impossible de supprimer ce dossier.", true));
      }
    });
  }

  async function updateOcr(action: (scope: CaseSelection) => Promise<OcrPreviewPage | null>) {
    if (!selection || !ocr) return false;
    let updated = false;
    await run("ocr", async () => {
      try {
        const page = await action(selection);
        if (!sameSelection(selectionRef.current, selection) || (page && page.sessionId !== ocr.sessionId)) return;
        setOcr(page);
        updated = true;
      } catch (error) {
        failure(error, "Impossible de charger cette page.");
      }
    });
    return updated;
  }

  async function approveOcr(pages: OcrApprovalPage[]) {
    if (!selection || !ocr || !backend.approveOcrReview) return;
    const approve = backend.approveOcrReview;
    await run("ocrApprove", async () => {
      try {
        setImportStage(null);
        setCancellingImport(false);
        const review = await approve(selection, ocr.sessionId, pages);
        if (!sameSelection(selectionRef.current, selection) || !sameSelection(selection, review.selection)) return;
        setOcr(null);
        showReview(review, ocr);
      } catch (error) {
        const page = error && typeof error === "object" && "ocr_page_blocked" in error
          && error.ocr_page_blocked && typeof error.ocr_page_blocked === "object"
          && "page" in error.ocr_page_blocked ? error.ocr_page_blocked.page : undefined;
        if (error === "import_cancelled") {
          setNotice({ text: "Analyse annulée. Vos corrections sont conservées." });
        } else if (typeof page === "number" && Number.isInteger(page) && page >= 0 && page < ocr.pageCount) {
          if (page !== ocr.page && backend.ocrPreviewPage) {
            const blockedPage = await backend.ocrPreviewPage(selection, page, undefined, ocr.sessionId).catch(() => null);
            if (blockedPage?.sessionId === ocr.sessionId && sameSelection(selectionRef.current, selection)) setOcr(blockedPage);
          }
          setNotice({ error: true, text: `Page ${page + 1} non transcrite : complétez le texte ou laissez la page de côté dans Détails et options.` });
        } else {
          failure(error, "Impossible de préparer la pseudonymisation. Vos corrections sont conservées.");
        }
      } finally {
        finishImportProgress();
      }
    });
  }

  // While the restoration is shown, a dropped Word document is restored.
  useEffect(() => {
    if (selection) void backend.setWordDrop?.(selection, page === "restore").catch(() => {});
  }, [backend, page, selection?.caseId, selection?.generation]);
  // What was read with an earlier dictionary is no longer offered.
  useEffect(() => { setWord(null); }, [active?.case.activeRevision]);

  async function guarded<T>(kind: Work, action: () => Promise<T>): Promise<T | null> {
    let outcome: T | null = null;
    await run(kind, async () => { outcome = await action(); });
    return outcome;
  }

  const wordActions: WordActions | null = selection && backend.pickWordRestore && backend.saveWordRestore
    && backend.revealWordRestore ? {
      pick: async () => {
        const picked = await guarded("file", () => backend.pickWordRestore!(selection));
        return picked?.kind === "restore" && sameSelection(selectionRef.current, selection) ? picked.restore : null;
      },
      save: (token, answers) => guarded("export", () => backend.saveWordRestore!(selection, token, answers)),
      reveal: async (token) => { await guarded("file", () => backend.revealWordRestore!(selection, token)); },
    } : null;

  async function openHeld(restore: boolean) {
    const token = held;
    if (!selection || token === null || !backend.openHeldWord) return;
    await run("import", async () => {
      try {
        const imported = await backend.openHeldWord!(selection, token, restore);
        if (sameSelection(selectionRef.current, selection)) showImported(imported, selection);
      } catch (error) {
        if (!sameSelection(selectionRef.current, selection)) return;
        failure(error, "Impossible d’ouvrir ce document.");
        if (expired(error)) await refreshAfter(selection);
      } finally {
        finishImportProgress();
      }
    });
  }

  function startNewDocument() {
    if (!storageReady || !active || blocked || draft || approved || ocr || deleting || hasInterrupted) return;
    setPage("case");
    void pick();
  }

  async function pick() {
    if (!selection) return;
    await run("import", async () => {
      try {
        setImportStage(null);
        setCancellingImport(false);
        const imported = await backend.pickDocument(selection).catch(async (error: unknown) => {
          if (error === "import_cancelled") return null;
          // A failed NeMo analysis cannot open another review (including a prior M8 review).
          if (error === "nemo_analysis_incomplete" || error === "nemo_model_missing" || isNemoFailure(error)
            || (model.contextual?.detection_engine === "nemo" && error !== "review_pending")) throw error;
          const pending = await backend.review(selection, null).catch(() => null);
          if (pending) return { kind: "review", review: pending } as const;
          throw error;
        });
        if (!sameSelection(selectionRef.current, selection)) return;
        if (imported) showImported(imported, selection);
        else setNotice({ text: "Import annulé." });
      } catch (error) {
        if (!sameSelection(selectionRef.current, selection)) return;
        failure(error, "Impossible d’analyser le fichier.");
        if (expired(error)) await refreshAfter(selection);
      } finally {
        finishImportProgress();
      }
    });
  }

  const prepareReview = useCallback((edits: ReviewEdits) =>
    backend.prepareReview!(draft!.selection, draft!.token, edits), [backend, draft]);

  const decideNames = draft?.names && backend.decideNames
    ? async (nameDecisions: NameAction[], decisions: Parameters<NonNullable<CaseBackend["decideNames"]>>[4]) => {
      const result = await backend.decideNames!(draft.selection, draft.token, draft.names!.revision, nameDecisions, decisions);
      // The single reply replaces the whole review, unless the user moved on meanwhile.
      if (sameSelection(selectionRef.current, draft.selection))
        setDraft(current => current?.token === draft.token ? { ...result.review, selection: current.selection, revisionId: current.revisionId } : current);
      return result;
    } : undefined;
  const saveDiagnostic = draft && backend.saveReviewDiagnostic && draft.nemoProfile === "experimental_s2"
    && draft.nemoLlmEnabled === false
    ? (advanced?: boolean, clientProjection?: FrontendGroupProjection) =>
      backend.saveReviewDiagnostic!(draft.selection, draft.token, advanced, clientProjection) : undefined;

  async function finishReview(edits?: ReviewEdits, direct = false, stamp?: string) {
    if (!draft || !sameSelection(selectionRef.current, draft.selection)) return;
    const pending = draft.identifierReviews?.length ?? 0;
    if (direct && (!edits || reviewConflict || (pending > 0
      && (edits.decisions?.length !== pending || edits.decisions.some(({ action }) => action === "automatic"))))) return;
    let refreshed: PreparedReview | undefined;
    await run("review", async () => {
      setReviewError(null);
      setReviewConflict(null);
      setExportCancelled(false);
      try {
        if (edits) {
          const result = stamp === undefined ? await backend.approve(draft.selection, draft.token, edits)
            : await backend.approve(draft.selection, draft.token, edits, stamp);
          if (!sameSelection(selectionRef.current, draft.selection)) return;
          if ("conflict" in result) {
            setReviewConflict(result);
            return;
          }
          if ("prepared" in result) {
            refreshed = result.prepared;
            setReviewError("review_values_changed");
            return;
          }
          const output = draft.ocrReviewed ? result.filename.replace(/\.(?:pdf|txt)$/i, ".md") : result.filename;
          setApproved(result);
          setFilename(output);
          setPreviewRequested(!direct);
          if (direct) {
            setDirectPublishing(true);
            try {
              await publishApproved(draft.selection, result.token, output);
            } finally {
              setDirectPublishing(false);
            }
          }
        } else {
          await backend.cancel(draft.selection, draft.token);
          setApproved(null);
          setDraft(null);
          setNotice({ text: "Revue annulée." });
        }
      } catch (error) {
        if (expired(error)) {
          setDraft(null);
          setApproved(null);
          failure(error, "Cette revue est arrivée à expiration.");
          await refreshAfter(draft.selection);
        } else {
          setReviewError(error);
        }
      }
    });
    return refreshed;
  }

  async function resumeReview() {
    if (!draft || !approved || !sameSelection(selectionRef.current, draft.selection)) return;
    await run("review", async () => {
      setReviewError(null);
      setExportCancelled(false);
      try {
        await backend.resumeReview(draft.selection, draft.token);
        setApproved(null);
      } catch (error) {
        if (expired(error)) {
          setApproved(null);
          setDraft(null);
          failure(error, "Cette revue est arrivée à expiration.");
          await refreshAfter(draft.selection);
        } else {
          setReviewError(error);
        }
      }
    });
  }

  async function publishApproved(scope: CaseSelection, token: string, output: string) {
    try {
      const record = await backend.exportFile(scope, token, output);
      if (!record) {
        setExportCancelled(true);
        return;
      }
      setApproved(null);
      setDraft(null);
      if (record.state !== "published") throw "recovery_required";
      setPage("case");
      const format = record.outputFormat === "md" ? "Markdown" : record.format === "pdf" ? "PDF" : "TXT";
      const correct = record.namesReview && record.canEditMappings ? record.id : undefined;
      setNotice({ text: `Fichier ${format} exporté.`, correct });
      try {
        await refreshHistory(scope);
      } catch {
        setNotice({ text: `Fichier ${format} exporté. L’historique n’a pas pu être actualisé.`, error: true, correct });
      }
    } catch (error) {
      if (expired(error) || error === "recovery_required" || error === "intervention_required") {
        setApproved(null);
        setDraft(null);
        await refreshAfter(scope);
        failure(error, "Impossible d’exporter le fichier.");
      } else {
        setReviewError(error);
      }
    }
  }

  async function exportFile() {
    if (!selection || !approved) return;
    await run("export", async () => {
      setReviewError(null);
      setExportCancelled(false);
      await publishApproved(selection, approved.token, filename);
    });
  }

  async function reopenMappings(id: string) {
    if (!selection || !backend.reopenMappings || draft || ocr) return;
    await run("review", async () => {
      try {
        const reopened = await backend.reopenMappings!(selection, id);
        if (!sameSelection(selectionRef.current, reopened.selection)) return;
        showReview(reopened);
        setPage("case");
      } catch (error) {
        if (error === "source_changed") setNotice({ error: true, text: "Le document d’origine a été modifié, déplacé ou supprimé : "
          + "cette copie ne peut pas être corrigée. Elle reste enregistrée et restaurable." });
        else failure(error, "Impossible de rouvrir cette revue enregistrée.");
      }
    });
  }

  async function changeHistoryVisibility(id: string, hidden: boolean) {
    const setHidden = backend.setExportHistoryHidden;
    if (!selection || !setHidden) return;
    await run("file", async () => {
      try {
        const view = await setHidden(selection, id, hidden);
        if (!sameSelection(selectionRef.current, view.selection)) return;
        updateSummary(view.case);
        setActive({ ...view, selection });
        setNotice({ text: hidden
          ? "Export retiré de l’historique. Le fichier reste sur le disque."
          : "Export réaffiché dans l’historique." });
      } catch (error) {
        failure(error, "Impossible de modifier l’affichage de cet export.");
      }
    });
  }

  async function fileAction(action: "reveal" | "verify" | "copyFile", id: string) {
    if (!selection) return;
    await run("file", async () => {
      let text: string;
      try {
        await backend[action](selection, id);
        const record = active?.documents.find(({ id: operationId }) => operationId === id);
        const format = record?.error === null && record.outputFormat === "md"
          ? "Markdown"
          : record?.error === null && record.format === "pdf" ? "PDF" : "TXT";
        text = action === "verify" ? "Fichier vérifié." : action === "reveal" ? "Dossier d’export ouvert." : `Fichier ${format} copié dans le presse-papiers.`;
      } catch (error) {
        text = messageFor(error, "Le fichier exporté n’a pas pu être vérifié.", true);
      }
      setChecks((current) => ({ ...current, [id]: text }));
    });
  }

  async function provision(kind: ModelKind, method: "download" | "local") {
    await run("model", async () => {
      try {
        if (method === "download") await backend.downloadModels(kind);
        else if (!(await backend.importModelPack(kind))) return;
        setNotice({ text: "Modèle installé et vérifié. Vous pouvez l’utiliser hors ligne." });
      } catch (error) {
        failure(error, "Impossible de préparer ce modèle local.");
      }
    });
  }

  const [installFailure, setInstallFailure] = useState<unknown>(null);
  const modelSizes = useCallback(() => backend.modelInstallation!(), [backend]);

  async function installModels(method: "download" | "folder", alongside = false) {
    const install = async () => {
      setInstallFailure(null);
      setInstalling(method === "download");
      try {
        if (method === "download") await backend.installModels!();
        else if (!(await backend.importModelsFolder!())) return;
      } catch (error) {
        setInstallFailure(error);
      } finally {
        setInstalling(false);
        setModel(await backend.modelStatus());
      }
    };
    await (alongside ? install() : run("model", install));
  }

  async function saveModelPreferences(preferences: ModelPreferences) {
    if (!backend.setModelPreferences) return;
    await run("model", async () => {
      try {
        await backend.setModelPreferences!(preferences);
        setModel(await backend.modelStatus());
      } catch (error) {
        failure(error, "Impossible d’enregistrer les préférences de modèles.");
      }
    });
  }

  // The button which changed the page is gone: the new title takes the focus.
  useEffect(() => {
    if (shownPage.current === page) return;
    shownPage.current = page;
    [...main.current?.querySelectorAll("h1") ?? []].find((title) => !title.closest("[hidden]"))?.focus();
  }, [page]);

  const labels = textes[reviewLanguage];
  const importInProgress = dropping || work === "import";
  const [elapsedSeconds, setElapsedSeconds] = useState(0);
  useEffect(() => {
    if (!importStage || importStage.elapsedMs === undefined) return;
    const started = performance.now() - importStage.elapsedMs;
    const update = () => setElapsedSeconds(Math.floor((performance.now() - started) / 1000));
    update();
    const timer = window.setInterval(update, 1000);
    return () => window.clearInterval(timer);
  }, [importStage]);
  const percent = importStage?.percent;
  const stageLabel = cancellingImport ? labels.cancellingLoad : labels.loading;

  const reading = importInProgress && importStage !== null;
  const progress: ReadingProgressProps | null = importStage && {
    label: stageLabel, percent: cancellingImport ? undefined : percent,
    written: cancellingImport || percent === undefined ? undefined : labels.percent(percent),
    elapsed: importStage.elapsedMs === undefined ? undefined : elapsedSeconds,
    cancel: labels.cancel, cancelling: cancellingImport,
    onCancel: () => void cancelDocumentImport(),
  };
  // After the last click on a preview, the bar names the step it is in.
  const approvalStep = !importStage || cancellingImport ? stageLabel
    : importStage.stage === "ocr" && importStage.total !== undefined
      ? labels.readingPages(Math.min((importStage.completed ?? 0) + 1, importStage.total), importStage.total)
      : importStage.stage === "nemo_detect" ? labels.findingNames
        : importStage.stage === "nemo_validate" || importStage.stage === "nemo_augment" ? labels.checkingNames
          : importStage.stage === "nemo"
            ? importStage.total !== undefined && importStage.completed === importStage.total
              ? labels.preparingReview : labels.openingModel
            : stageLabel;
  // Nothing can be read before the detection model is installed. Restoring needs
  // no model, so the first start can be left for later.
  const nemoOnly = model.contextual?.detection_engine === "nemo" ? model.nemo : model;
  const required = namesVersion
    ? [model.nemo, model.ocr, model.orientation, model.slanet].find((pack) => pack?.state === "failed" || pack?.state === "downloading")
    : nemoOnly;
  const firstStart = storageReady && !active && !welcomeSkipped && startup?.cases.length === 0 && startup.issues.length === 0
    && (required?.state === "failed" || required?.state === "downloading");
  const published = active ? publishedDocuments(active.documents) : [];
  const canWrite = namesVersion && Boolean(backend.prepareMessage);
  const messageTexts = textesMessage[reviewLanguage];
  const step = (number: number, title: string) => canWrite ? messageTexts.step(number, title) : title;
  const namesMode = model.contextual?.detection_engine === "nemo" && model.contextual.nemo_detector === "gliner25_c11_names";
  // The names version installs everything with one click.
  const oneClick = namesVersion && backend.installModels
    ? <ModelInstallation model={model} sizes={modelSizes} running={installing} failure={installFailure} disabled={blocked || installing}
        language={reviewLanguage} onInstall={(alongside) => void installModels("download", alongside)} onImport={() => void installModels("folder")}
        onCancel={() => void backend.cancelModelInstallation!()} />
    : null;
  const tools = { model, disabled: blocked, language: reviewLanguage,
    onDownload: (kind: ModelKind) => void provision(kind, "download"),
    onImport: (kind: ModelKind) => void provision(kind, "local") };

  const previewPassage = draft?.names && backend.previewHiddenPassage
    ? (nameDecisions: NameAction[], start: number, end: number) =>
      backend.previewHiddenPassage!(draft.selection, draft.token, draft.names!.revision, nameDecisions, start, end)
    : undefined;
  const previewLeft = draft?.names && backend.previewLeftValue
    ? (nameDecisions: NameAction[], start: number, end: number) =>
      backend.previewLeftValue!(draft.selection, draft.token, draft.names!.revision, nameDecisions, start, end)
    : undefined;

  return (
    <div className="shell case-shell" onDragOver={(event) => event.preventDefault()} onDrop={(event) => event.preventDefault()}>
      <Sidebar entries={(startup?.cases ?? []).map((item) => ({
        id: item.id, name: item.name, date: item.lastUsedAt, kind: "folder",
      }))} selectedId={active?.case.id ?? ""} info={info} language={reviewLanguage}
        disabled={caseSelectionBlocked} mutationsDisabled={caseNavigationBlocked} pinSelected
        onSelect={(id) => {
          // Another case asks first when a message would be lost.
          const losing = unsavedMessage.current && id !== selectionRef.current?.caseId;
          if (!blocked && !draft && !ocr && !losing) setPage("case");
          void open(id);
        }} onDelete={(id) => {
          setDeleting(startup?.cases.find((item) => item.id === id) ?? null);
          setDeleteError(null);
        }} canCreate={storageReady} onCreate={() => { setPage("case"); setWelcomeSkipped(true); setNameForm({ mode: "create", value: "" }); }}
        onSettings={() => setPage("settings")} settingsOpen={page === "settings" && !draft} note={namesShown ? textes[reviewLanguage].reread : undefined}
        settingsDisabled={Boolean(draft || ocr || dropping || (work && work !== "model"))} />
      {draft?.names ?
        <NamesReview key={draft.token} draft={draft} approved={approved} busy={blocked} language={reviewLanguage}
          exporting={work === "export" || directPublishing} exportCancelled={exportCancelled} error={reviewError}
          conflict={reviewConflict} context={active?.case.name} onClose={() => void finishReview()} onApprove={finishReview}
          onPrepare={backend.prepareReview ? prepareReview : undefined} onDecideNames={decideNames}
          onPreviewPassage={previewPassage} onPreviewLeft={previewLeft}
          onBack={() => void resumeReview()} onExport={() => void exportFile()} onSaveDiagnostic={saveDiagnostic}
          onResolveIssue={() => setReviewConflict(null)} /> :
      draft ?
        <ReviewWorkspace key={draft.token} draft={draft} approved={approved} filename={filename}
    sourceRaster={reviewRaster?.token === draft.token ? reviewRaster : null}
    language={reviewLanguage} onLanguage={setReviewLanguage} busy={blocked}
    exporting={work === "export" || directPublishing} previewRequested={previewRequested}
    exportCancelled={exportCancelled} error={reviewError} conflict={reviewConflict}
    context={active?.case.name} onClose={() => void finishReview()} onApprove={finishReview}
    onPrepare={backend.prepareReview ? prepareReview : undefined}
    onDecideNames={decideNames}
    assistance={draft.detectionEngine !== "nemo" && model.contextual?.runtime_available && model.contextual.cache.state === "ready" ? backend.assistance : undefined}
    assistanceSelection={draft.selection}
    augmentationEnabled={draft.detectionEngine !== "nemo" && model.contextual?.augmentation_enabled === true}
    validatorEnabled={draft.detectionEngine !== "nemo" && model.contextual?.contextual_enabled === true}
    onBack={() => void resumeReview()} onFilename={setFilename} onExport={() => void exportFile()}
    onSuggestAlias={backend.suggestMappingAlias ? (span, category, currentAliases) =>
      backend.suggestMappingAlias!(draft.selection, draft.token, span, category, currentAliases) : undefined}
    onSaveDiagnostic={saveDiagnostic}
    onSuggestGroupAlias={backend.suggestGroupAlias && backend.prepareReview ?
      (groupId, spans, detached, currentAliases, expectedAlias) =>
        backend.suggestGroupAlias!(draft.selection, draft.token, groupId, spans, detached, currentAliases, expectedAlias) : undefined}
    onConfirmCandidateGroup={backend.confirmCandidateGroup && backend.prepareReview ?
      (groupId, spans, edits) => backend.confirmCandidateGroup!(draft.selection, draft.token, groupId, spans, edits) : undefined}
    onConfirmDraftIdentityGroup={backend.confirmDraftIdentityGroup && backend.prepareReview ?
      (groupId, spans, edits) => backend.confirmDraftIdentityGroup!(draft.selection, draft.token, groupId, spans, edits) : undefined}
    onResolveIssue={() => setReviewConflict(null)} /> :
      <main className="workspace" ref={main}>
        {!namesShown && <p className="demo-warning" role="status"><AlertTriangle size={15} aria-hidden="true" /> Import expérimental {namesMode ? "TXT" : "TXT et PDF"} — utilisez uniquement des documents synthétiques, sans données client.</p>}
        {update && (page === "case" || page === "restore") && !ocr && !recording
          && <UpdateBanner update={update} language={reviewLanguage} />}
        <Feedback notice={notice} disabled={blocked || Boolean(draft || ocr)} onInstall={() => setPage("settings")}
          onCorrect={backend.reopenMappings ? (id) => void reopenMappings(id) : undefined} />
        {reading && progress && <div className="reading-screen">
          <h1>{labels.reading}</h1>
          <ReadingProgress {...progress} />
          <p className="case-meta">{labels.local}</p>
        </div>}
        <div hidden={reading}>
          {page === "settings" ? <div className="settings-page">
            <h1 tabIndex={-1}>{labels.settings}</h1>
            <ThemeChoice language={reviewLanguage} />
            <label className="review-language">{reviewStrings[reviewLanguage].language}
              <select value={reviewLanguage} onChange={(event) => setReviewLanguage(event.target.value as ReviewLanguage)}>
                <option value="fr">Français</option><option value="en">English</option>
              </select>
            </label>
            <p>Les documents et le dictionnaire du dossier restent sur cet ordinateur.</p>
            <p className="case-meta">PseudoCraft {__APP_VERSION__}</p>
            {update && <UpdateSettings update={update} language={reviewLanguage} />}
            {storageReady && !namesVersion && <ModelPreparation model={model} />}
            {storageReady && oneClick}
            {storageReady && !namesVersion && <ModelTools {...tools} onPreferences={backend.setModelPreferences ? saveModelPreferences : undefined} />}
            <div className="result-actions">
              <button className="button" disabled={caseNavigationBlocked}
                onClick={() => { setPage("case"); void initialize(true); }}>Vérifier les exports interrompus</button>
              <button className="button" onClick={() => setPage("case")}>{labels.back}</button>
            </div>
          </div>
          : firstStart ? <div className="settings-page first-start">
            <h1>{labels.welcome}</h1>
            <p>{labels.welcomeNote}</p>
            {oneClick ?? <ModelTools {...tools} technical={false} />}
            <div className="result-actions">
              <button className="button" onClick={() => setWelcomeSkipped(true)}>{installing || model.installation ? labels.laterInstalling : labels.later}</button>
            </div>
          </div>
          : <>
            {storageReady && !namesVersion && <ModelPreparation model={model} />}
            {storageReady && !namesVersion && model.state === "failed" && <p className="feedback">
              Le modèle de pseudonymisation GLiNER n’est pas disponible.{" "}
              <button type="button" className="text-button" disabled={Boolean(ocr || dropping)}
                onClick={() => setPage("settings")}>Gérer les modèles locaux</button>
            </p>}
            <section className="case-masthead" aria-labelledby="case-heading">
              <div className="case-heading-row"><div>
                <h1 id="case-heading" tabIndex={-1}>{active?.case.name ?? "Dossiers de pseudonymisation"}</h1>
                {active && <p className="case-meta">{(() => { const count = exportedFiles(active.documents); return `${count} ${count === 1 ? "document exporté" : "documents exportés"}`; })()}
                  <span aria-hidden="true"> · </span>{active.mappingCount} {active.mappingCount === 1 ? "correspondance" : "correspondances"} dans le dictionnaire local</p>}
              </div>
              {active && <div className="result-actions">
                {(page === "restore" || page === "message") && <button className="button" onClick={() => setPage("case")}>{labels.back}</button>}
                <button className="button" disabled={caseNavigationBlocked} onClick={() => setNameForm({ mode: "rename", value: active.case.name })}>Renommer</button>
                <button className="button" disabled={caseSelectionBlocked} onClick={() => void open(null)}>Fermer le dossier</button>
              </div>}</div>
              {nameForm && !ocr && <form className="case-name-form" onSubmit={(event) => { event.preventDefault(); void saveName(); }}>
            <label>Nom du dossier <input autoComplete="off" spellCheck={false} required maxLength={200} disabled={blocked || !storageReady}
              value={nameForm.value} onChange={(event) => setNameForm({ ...nameForm, value: event.target.value })} /></label>
            <button type="submit" className="button primary" disabled={!nameForm.value.trim() || blocked || !storageReady}>{nameForm.mode === "create" ? "Créer le dossier" : "Enregistrer le nom"}</button>
            <button type="button" className="button" disabled={blocked} onClick={() => setNameForm(null)}>Annuler</button>
          </form>}
          {work === "storage" && <p role="status">Ouverture des dossiers et vérification des exports…</p>}
          {!storageReady && work !== "storage" && <button className="button" disabled={blocked}
            onClick={() => void initialize(true)}>Réessayer l’ouverture des dossiers</button>}
          {startup && startup.issues.length > 0 && <div className="feedback error" role="status">
            <strong>Des exports nécessitent une intervention.</strong>
            <ul>{startup.issues.map(({ operationId, error }) => <li key={operationId}>
              {messageFor(error, "Cet export n’a pas pu être vérifié.", true)}
            </li>)}</ul>
          </div>}
          {!active && storageReady && !nameForm && <div className="desk-welcome">
            <div className="desk-welcome-icon"><FolderOpen size={27} aria-hidden="true" /></div>
            <h2>Un dossier par affaire</h2>
            <p>Sélectionnez un dossier ou créez-en un pour commencer.</p>
            <p>Les documents d’une même affaire partagent leur dictionnaire. Vous pourrez rétablir les noms dans la réponse de votre outil IA.</p>
            <button type="button" className="button primary" disabled={blocked} onClick={() => setNameForm({ mode: "create", value: "" })}>
              Créer un dossier <ArrowRight size={17} aria-hidden="true" />
            </button>
          </div>}
        </section>

        {active && <>
          {held !== null && page === "case" && <section className="word-held" aria-label="Document déjà pseudonymisé">
            <p role="status">Ce document contient des noms de remplacement de ce dossier.</p>
            <button type="button" className="button primary" disabled={blocked} onClick={() => void openHeld(true)}>
              Retrouver les vrais noms
            </button>
            <button type="button" className="button" disabled={blocked} onClick={() => void openHeld(false)}>
              Anonymiser comme un nouveau document
            </button>
          </section>}
          <div id="section-protect" className={canWrite ? "steps" : undefined} hidden={page !== "case"}>
            <section className="protect-panel" aria-label="Nouveau document à pseudonymiser">
              {!ocr && <h2>{step(1, labels.anonymize)}</h2>}
              {!ocr && <div className="depot">
                <strong>{labels.drop}</strong>
                <p id="drop-note">{labels.dropNote}</p>
                <button className="button primary drop-zone" aria-describedby="drop-note"
                  disabled={!storageReady || blocked || Boolean(draft || approved || deleting || hasInterrupted)}
                  onClick={() => void pick()}>
                  {importInProgress ? <><LoaderCircle className="spinner" size={18} aria-hidden="true" /> {stageLabel}</>
                    : <><FileUp size={18} aria-hidden="true" /> {labels.choose}</>}
                </button>
              </div>}
              {work === "ocrApprove" && progress && <ReadingProgress {...progress} label={approvalStep} />}
              {hasInterrupted && <p className="feedback error">Un export a été interrompu. <button className="text-button" disabled={caseNavigationBlocked}
                onClick={() => void initialize(true)}>Vérifier les exports interrompus</button></p>}
              {ocr && <OcrPreview key={ocr.sessionId} page={ocr} busy={blocked} preparing={work === "ocrApprove"}
                onPage={backend.ocrPreviewPage
                  ? (page) => void updateOcr((scope) => backend.ocrPreviewPage!(scope, page, undefined, ocr.sessionId)) : undefined}
                onRotation={backend.ocrPreviewPage
                  ? (rotation) => updateOcr((scope) => backend.ocrPreviewPage!(scope, ocr.page,
                    rotation === "auto" ? undefined : rotation, ocr.sessionId, rotation === "auto")) : undefined}
                onContinue={backend.approveOcrReview ? (pages) => void approveOcr(pages) : undefined}
                onClose={() => void updateOcr(async (scope) => { await backend.closeOcrPreview?.(scope, ocr.sessionId); return null; })} />}
            </section>
          </div>
          <div className={canWrite ? "steps" : undefined}>
          {canWrite && <section className="answer-card" hidden={page !== "case" || Boolean(ocr)}>
            <div><h2>{step(2, messageTexts.title)}</h2><p>{messageTexts.card}</p></div>
            <button className="button primary" disabled={Boolean(work || dropping || deleting || ocr)} onClick={() => setPage("message")}>{messageTexts.open}</button>
          </section>}
          <section className="answer-card" hidden={page !== "case" || Boolean(ocr)}>
            <div><h2>{canWrite ? step(3, labels.realNames) : published.length > 0 ? labels.answerTitle : labels.realNames}</h2><p>{published.length > 0 ? labels.answerNote : labels.restoreNote}</p></div>
            <button className="button primary" disabled={Boolean(work || dropping || deleting || ocr)} onClick={() => setPage("restore")}>{labels.realNames}</button>
          </section>
          </div>
          {canWrite && <MessageWorkspace key={active.selection.generation} memory={message.current} backend={backend} active={active} language={reviewLanguage}
            shown={page === "message"} disabled={!storageReady || blocked || Boolean(draft || ocr || deleting)}
            onBusy={(action) => guarded("review", async () => {
              try { return await action(); } finally { finishImportProgress(); }
            })} onInstall={() => setPage("settings")}
            onRestore={() => setPage("restore")} onCopied={() => void refreshAfter(active.selection)} onUnsaved={markMessage} />}
          <div id="section-history" hidden={page !== "case" || Boolean(ocr)}>
            <CaseHistory key={active.selection.generation} documents={active.documents} disabled={!storageReady || blocked || Boolean(draft || deleting)} checks={checks}
              onAction={(action, id) => void fileAction(action, id)}
              onReopen={backend.reopenMappings ? (id) => void reopenMappings(id) : undefined}
              onVisibility={backend.setExportHistoryHidden ? (id, hidden) => void changeHistoryVisibility(id, hidden) : undefined}
              onImport={startNewDocument} importDisabled={Boolean(hasInterrupted)} />
          </div>
          <div id="section-restore" hidden={page !== "restore"}>
            <CaseRestoration key={active.selection.generation} backend={backend} active={active} language={reviewLanguage}
              canCopy={info.copy_text} disabled={!storageReady || blocked || Boolean(draft || deleting)}>
              {wordActions && <WordRestore actions={wordActions} result={word} onResult={setWord}
                disabled={!storageReady || blocked || Boolean(draft || deleting)} />}
            </CaseRestoration>
          </div>
        </>}
          </>}
        </div>
      </main>}
      {caseSwitch && <ConfirmCaseSwitch name={caseSwitch.name} busy={blocked} error={caseSwitchError}
        onStay={() => setCaseSwitch(null)} onDiscard={() => void discardAndSwitch()} />}
      {leaveMessage && <ConfirmLeaveMessage language={reviewLanguage} onStay={() => setLeaveMessage(null)}
        onLeave={() => { const leave = leaveMessage; setLeaveMessage(null); leave(); }} />}
      {deleting && <ConfirmDelete name={deleting.name} durable busy={blocked} error={deleteError}
        onClose={() => setDeleting(null)} onConfirm={() => void deleteConfirmed(deleting)} />}
    </div>
  );
}

function CaseRestoration({ active, backend, language, canCopy, disabled, children }: {
  /** The Word document, under the same title. */
  children?: ReactNode;
  active: CaseView;
  backend: CaseBackend;
  language: ReviewLanguage;
  canCopy: boolean;
  disabled: boolean;
}) {
  const [input, setInput] = useState("");
  const [copy, setCopy] = useState<(Notice & { request: typeof restore }) | null>(null);
  const [copying, setCopying] = useState(false);
  const copyingRef = useRef(false);
  const selection = active.selection;
  // Native chooses the dictionary. A new export of the case renews the result.
  const revision = active.case.activeRevision;
  const restore = useCallback((text: string) => backend.restore(selection, text),
    [backend, selection, revision]);
  const { result, error, pending } = useRestoration(restore, input, true);
  const found = new Set(result?.segments.flatMap((segment) => segment.is_restored && segment.category
    ? [categoryOf(segment.category)] : []));
  const kinds = textesRevue[language].kinds;

  async function copyResult() {
    if (!result || copyingRef.current) return;
    copyingRef.current = true;
    setCopying(true);
    setCopy(null);
    try {
      await backend.copyText(selection, input);
      setCopy({ text: "Résultat copié.", request: restore });
    } catch (error) {
      setCopy({ text: messageFor(error, "Impossible de copier le texte restauré.", true), error: true, request: restore });
    } finally {
      copyingRef.current = false;
      setCopying(false);
    }
  }

  return <section className="restore-panel" aria-labelledby="restore">
    <h2 id="restore">Retrouver les vrais noms</h2>
    <p className="panel-lead">Collez la réponse de votre outil IA. PseudoCraft rétablit les valeurs d’origine reconnues, sur cet ordinateur.</p>
    <p className="active-dictionary">Dossier <strong>{active.case.name}</strong></p>
    <div className="text-grid">
      <div className="text-column">
        <label className="text-label" htmlFor="llm-response">Réponse IA</label>
        <textarea id="llm-response" value={input} readOnly={copying || disabled} autoComplete="off" spellCheck={false}
          placeholder="Coller la réponse de ChatGPT, Claude ou Gemini…"
          onPaste={(event) => {
            if (copying || disabled || !event.clipboardData.types.includes("text/plain")) return;
            event.preventDefault();
            const element = event.currentTarget;
            const first = sourceOffset(input, element.selectionStart);
            const last = sourceOffset(input, element.selectionEnd);
            const pasted = event.clipboardData.getData("text/plain");
            const caret = element.selectionStart + pasted.replaceAll("\r\n", "\n").length;
            setInput(input.slice(0, first) + pasted + input.slice(last));
            setCopy(null);
            requestAnimationFrame(() => { if (element === document.activeElement) element.setSelectionRange(caret, caret); });
          }}
          onChange={(event) => { setInput(event.target.value); setCopy(null); }} />
        <div className="inline-actions"><button disabled={!input || copying} onClick={() => { setInput(""); setCopy(null); }}>Effacer</button></div>
      </div>
      <div className="text-column">
        <p className="text-label" aria-hidden="true">Résultat local</p>
        <div className="text-output" role="region" aria-label="Texte restauré" aria-busy={pending} tabIndex={0}>
          {result ? result.segments.map((segment, index) => segment.is_restored
            ? <mark key={index} title={segment.original_pseudonym ?? undefined}
              className={segment.category ? `of-${categoryOf(segment.category)}` : undefined}>{segment.text}</mark>
            : <span key={index}>{segment.text}</span>)
            : <p className={error ? "error" : "placeholder"} role={error ? "alert" : undefined}>
              {error ?? (pending ? "Restauration en cours…" : "Le texte restauré apparaîtra ici.")}
            </p>}
        </div>
        {found.size > 0 && <ul className="names-legend restored-legend" aria-label="Légende">
          {[...found].map((category) => <li key={category} className={`names-key of-${category}`}>{kinds[category]}</li>)}
        </ul>}
        <p className="occurrence-count" role="status">{result && `${result.restored_count} occurrence(s) restaurée(s)`}</p>
      </div>
    </div>
    <div className="copy-row">
      <Feedback notice={copy?.request === restore ? copy : null} />
      <button className="button primary" disabled={!canCopy || !result?.plain_text || disabled || copying} onClick={() => void copyResult()}>
        <Clipboard size={17} aria-hidden="true" /> Copier le résultat
      </button>
    </div>
    {children}
  </section>;
}
