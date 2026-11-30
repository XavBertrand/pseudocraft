import { useEffect, useEffectEvent, useRef, useState } from "react";
import { AlertTriangle, Check, CheckCircle2, Clipboard, FileUp, FolderOpen, LoaderCircle } from "lucide-react";
import examples from "../../../tests/fixtures/examples.json";
import { ConfirmDelete } from "./components/ConfirmDelete";
import { ReviewDialog } from "./components/ReviewDialog";
import { Sidebar } from "./components/Sidebar";
import { useRestoration } from "./hooks/useRestoration";
import { connectBackend, messageFor } from "./lib/backend";
import type { ModelStatus, NativeDropEvent, ReviewDraft, ReviewEdits, SessionSummary, WorkspaceBackend } from "./types/workspace";

type Notice = { text: string; error?: boolean };

function Feedback({ notice }: { notice: Notice | null }) {
  return notice && <p className={notice.error ? "feedback error" : "feedback"} role={notice.error ? "alert" : "status"}>{notice.text}</p>;
}

export function App({ connect = connectBackend }: { connect?: () => Promise<WorkspaceBackend> }) {
  const [backend, setBackend] = useState<WorkspaceBackend | null>(null);
  const [model, setModel] = useState<ModelStatus>({ state: "loading" });
  const [modelAttempt, setModelAttempt] = useState(0);
  const [review, setReview] = useState<ReviewDraft | null>(null);
  const [reviewError, setReviewError] = useState<string | null>(null);
  const [reviewBusy, setReviewBusy] = useState(false);
  const [selection, setSelection] = useState<number | undefined>();
  const [writing, setWriting] = useState(false);
  const selecting = useRef<Promise<unknown>>(Promise.resolve());
  const reviewRequest = useRef(0);
  const reviewAction = useRef(false);
  const writingRef = useRef(false);
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [selectedId, setSelectedId] = useState("");
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [nativeJobs, setNativeJobs] = useState(0);
  const [dragging, setDragging] = useState(false);
  const [pendingDelete, setPendingDelete] = useState<SessionSummary | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const deletingRef = useRef(false);
  const [fileNotice, setFileNotice] = useState<Notice | null>(null);
  const [copyNotice, setCopyNotice] = useState<Notice | null>(null);
  const [copying, setCopying] = useState(false);
  const [dictionaryChanged, setDictionaryChanged] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const dropZone = useRef<HTMLButtonElement>(null);
  const fileJob = useRef(false);
  const currentSelection = useRef("");
  const currentInput = useRef("");
  const copyRevision = useRef(0);
  const fileRevision = useRef(0);
  const experimental = backend?.experimental;
  const hasSelection = !experimental || selection !== undefined;
  const processing = busy || nativeJobs > 0;
  const sensitiveAction = Boolean(experimental && (writing || copying || review || processing || pendingDelete));
  const selected = sessions.find((session) => session.id === selectedId);
  const browserMode = backend?.info.mode === "browser_preview";
  const { result, error: restoreError, pending } = useRestoration(backend, selected?.id ?? "", input, selection);

  function resetCopy() {
    copyRevision.current++;
    setCopyNotice(null);
    setCopying(false);
  }

  function selectSession(id: string, native = experimental) {
    if (id === currentSelection.current) return;
    currentSelection.current = id;
    const revision = ++fileRevision.current;
    setSelectedId(id);
    setSelection(undefined);
    setDictionaryChanged(!native && Boolean(currentInput.current));
    if (native) {
      currentInput.current = "";
      setInput("");
    }
    setFileNotice(null);
    resetCopy();
    if (native) {
      selecting.current = selecting.current.catch(() => {}).then(async () => {
        if (currentSelection.current !== id) return;
        try {
          const lease = await native.select(id || null);
          if (fileRevision.current === revision) setSelection(lease);
        } catch (error) {
          if (fileRevision.current === revision) {
            currentSelection.current = "";
            setSelectedId("");
            setFileNotice({ text: messageFor(error, "Impossible de sélectionner ce dossier.", true), error: true });
          }
        }
      });
    }
  }

  function addSession(session: SessionSummary) {
    setSessions((previous) => [session, ...previous.filter(({ id }) => id !== session.id)]);
  }

  useEffect(() => {
    let mounted = true;
    void (async () => {
      try {
        const connection = await connect();
        const entries = await connection.listSessions();
        if (!mounted) return;
        setSessions(entries);
        if (connection.experimental && entries[0]) {
          const lease = await connection.experimental.select(entries[0].id);
          if (!mounted) return;
          setSelection(lease);
        }
        currentSelection.current = entries[0]?.id ?? "";
        setSelectedId(currentSelection.current);
        setBackend(connection);
      } catch (error) {
        if (mounted) setFileNotice({
          text: messageFor(error, "Impossible de connecter le moteur local. Relancez PseudoCraft."),
          error: true,
        });
      }
    })();
    return () => { mounted = false; };
  }, [connect]);

  const onNativeDrop = useEffectEvent((payload: NativeDropEvent) => {
    if (payload.status === "started") {
      setNativeJobs((jobs) => jobs + 1);
      setFileNotice(null);
      return;
    }
    setNativeJobs((jobs) => Math.max(0, jobs - 1));
    if ("Err" in payload.result) {
      setFileNotice({ text: messageFor(payload.result.Err, "Impossible de traiter le fichier déposé."), error: true });
      return;
    }
    addSession(payload.result.Ok);
    selectSession(payload.result.Ok.id);
  });

  useEffect(() => {
    if (!backend?.onNativeDrop) return;
    let mounted = true;
    const listener = backend.onNativeDrop((payload) => {
      if (mounted) onNativeDrop(payload);
    });
    void listener.catch(() => {
      if (mounted) setFileNotice({ text: "Le glisser-déposer natif est indisponible. Utilisez Parcourir.", error: true });
    });
    return () => {
      mounted = false;
      void listener.then((unlisten) => unlisten(), () => {});
    };
  }, [backend]);

  useEffect(() => {
    if (!experimental) return;
    let active = true;
    let retry: ReturnType<typeof setTimeout>;
    async function update() {
      try {
        const status = await experimental!.modelStatus();
        if (!active) return;
        setModel(status);
        if (status.state === "loading" || status.state === "downloading") retry = setTimeout(update, 250);
      } catch {
        if (active) setModel({ state: "failed", error: "model_initialization" });
      }
    }
    void update();
    return () => { active = false; clearTimeout(retry); };
  }, [experimental, modelAttempt]);

  async function retryModel() {
    if (!experimental) return;
    setModel({ state: "loading" });
    try {
      await experimental.retryModel();
      setModelAttempt((attempt) => attempt + 1);
    } catch {
      setModel({ state: "failed", error: "model_initialization" });
    }
  }

  async function fetchReview(token: string | null): Promise<boolean> {
    if (!experimental) return false;
    const request = ++reviewRequest.current;
    const draft = await experimental.review(token).catch(async (error: unknown) => {
      if (token && reviewRequest.current === request) {
        const pending = await experimental.review(null);
        if (pending) return pending;
      }
      throw error;
    });
    if (reviewRequest.current !== request || !draft) return false;
    setReviewError(null);
    setFileNotice(null);
    setReview(draft);
    return true;
  }

  function reviewFailure(error: unknown) {
    setFileNotice({ text: messageFor(error, "Impossible de préparer la revue du TXT.", true), error: true });
  }

  const onExperimentalDrop = useEffectEvent(async (payload: NativeDropEvent<string>) => {
    if (payload.status === "started") {
      setNativeJobs((jobs) => jobs + 1);
      return;
    }
    try {
      if ("Ok" in payload.result) {
        await fetchReview(payload.result.Ok);
      } else {
        const error = payload.result.Err;
        if (error === "busy" && (writingRef.current || fileJob.current || deletingRef.current || copying)) return;
        if (error === "review_pending" && (review || await fetchReview(null))) return;
        reviewFailure(error);
      }
    } catch (error) {
      reviewFailure(error);
    } finally {
      setNativeJobs((jobs) => Math.max(0, jobs - 1));
    }
  });

  useEffect(() => {
    if (!experimental) return;
    let active = true;
    const listener = experimental.onDrop((payload) => {
      if (active) void onExperimentalDrop(payload);
    });
    const request = ++reviewRequest.current;
    void listener.then(() => experimental.review(null)).then((draft) => {
      if (active && draft && request === reviewRequest.current) setReview(draft);
    }).catch(() => {
      if (active) setFileNotice({ text: "Le glisser-déposer natif est indisponible. Utilisez Parcourir.", error: true });
    });
    return () => { active = false; void listener.then((unlisten) => unlisten(), () => {}); };
  }, [experimental]);

  async function pickReview() {
    if (!experimental || fileJob.current || model.state !== "ready") return;
    fileJob.current = true;
    setBusy(true);
    setFileNotice(null);
    try {
      const token = await experimental.pickReview().catch(async (error: unknown) => {
        if (error === "review_pending" && await fetchReview(null)) return undefined;
        throw error;
      });
      if (token) await fetchReview(token);
      else if (token === null) setFileNotice({ text: "Import annulé." });
    } catch (error) {
      reviewFailure(error);
    } finally {
      fileJob.current = false;
      setBusy(false);
    }
  }

  async function finishReview(edits?: ReviewEdits) {
    if (!experimental || !review || reviewAction.current) return;
    reviewAction.current = true;
    setReviewBusy(true);
    setReviewError(null);
    reviewRequest.current++;
    try {
      if (edits) {
        const session = await experimental.approve(review.token, edits);
        addSession(session);
        selectSession(session.id);
      } else {
        await experimental.cancel(review.token);
        setFileNotice({ text: "Revue annulée." });
      }
      setReview(null);
      requestAnimationFrame(() => dropZone.current?.focus());
    } catch (error) {
      if (error === "review_expired") {
        setReview(null);
        reviewFailure(error);
      } else {
        setReviewError(messageFor(error, "Impossible de valider la revue. Réessayez.", true));
      }
    } finally {
      reviewAction.current = false;
      setReviewBusy(false);
    }
  }

  async function runFile(work: () => Promise<SessionSummary | null>) {
    if (fileJob.current) return;
    fileJob.current = true;
    const revision = ++fileRevision.current;
    setBusy(true);
    setFileNotice(null);
    try {
      const session = await work();
      if (session) {
        addSession(session);
        if (fileRevision.current === revision) selectSession(session.id);
      }
    } catch (error) {
      if (fileRevision.current === revision) setFileNotice({
        text: messageFor(error, "La démonstration n’a pas pu traiter ce fichier."), error: true,
      });
    } finally {
      fileJob.current = false;
      setBusy(false);
    }
  }

  function filesSelected(files: FileList | File[] | null) {
    if (!backend?.processFileName || !files?.length || fileJob.current) return;
    setDragging(false);
    if (files.length !== 1) {
      setFileNotice({ text: messageFor("invalid_selection", ""), error: true });
      return;
    }
    const name = files[0].name;
    void runFile(() => backend.processFileName!(name));
  }

  function editInput(text: string) {
    currentInput.current = text;
    setInput(text);
    setDictionaryChanged(false);
    resetCopy();
  }

  function closeDelete() {
    if (deletingRef.current) return;
    setPendingDelete(null);
    setDeleteError(null);
  }

  async function deleteConfirmed(session: SessionSummary) {
    if (!backend || deletingRef.current) return;
    deletingRef.current = true;
    setDeleting(true);
    setDeleteError(null);
    try {
      await backend.deleteSession(session.id);
      setSessions((previous) => previous.filter(({ id }) => id !== session.id));
      if (currentSelection.current === session.id) {
        selectSession(experimental ? "" : sessions.find(({ id }) => id !== session.id)?.id ?? "");
        requestAnimationFrame(() => dropZone.current?.focus());
      }
      setPendingDelete(null);
      if (experimental) setFileNotice({ text: "Dossier supprimé. Les fichiers exportés sont conservés." });
    } catch (error) {
      setDeleteError(messageFor(error, "Impossible de supprimer ce dossier.", Boolean(experimental)));
    } finally {
      deletingRef.current = false;
      setDeleting(false);
    }
  }

  async function fileAction(action: "reveal" | "copyFile" | "exportFile") {
    if (!backend || !selected || !hasSelection || writingRef.current) return;
    const revision = fileRevision.current;
    writingRef.current = true;
    setWriting(true);
    setFileNotice(null);
    try {
      if (action === "exportFile") {
        const exported = await experimental?.exportFile(selected.id, selection!);
        if (fileRevision.current !== revision) return;
        if (!exported) {
          setFileNotice({ text: "Export annulé." });
          return;
        }
        setSessions((previous) => previous.map((session) => session.id === exported.id ? exported : session));
      } else {
        await backend[action](selected.id, selection);
      }
      if (fileRevision.current === revision) setFileNotice({
        text: action === "exportFile" ? "Fichier TXT exporté."
          : action === "copyFile" ? (experimental ? "Fichier TXT copié dans le presse-papiers." : "Fichier de démonstration copié dans le presse-papiers.")
            : experimental ? "Dossier d’export ouvert." : "Dossier de démonstration ouvert.",
      });
    } catch (error) {
      if (fileRevision.current === revision) setFileNotice({
        text: messageFor(error, action === "copyFile" ? "Impossible de copier le fichier."
          : action === "exportFile" ? "Impossible d’exporter le fichier." : "Impossible d’ouvrir le dossier.", Boolean(experimental)),
        error: true,
      });
    } finally {
      writingRef.current = false;
      setWriting(false);
    }
  }

  async function copyResult() {
    if (!backend || !selected || !result || copying || sensitiveAction || !hasSelection) return;
    const revision = ++copyRevision.current;
    setCopying(true);
    setCopyNotice(null);
    try {
      await backend.copyText(selected.id, input, selection);
      if (copyRevision.current === revision) setCopyNotice({ text: "Résultat copié." });
    } catch (error) {
      if (copyRevision.current === revision) setCopyNotice({
        text: messageFor(error, "Impossible de copier dans le presse-papiers.", Boolean(experimental)), error: true,
      });
    } finally {
      if (copyRevision.current === revision) setCopying(false);
    }
  }

  return (
    <div className="shell" onDragOver={(event) => event.preventDefault()} onDrop={(event) => event.preventDefault()}>
      <Sidebar sessions={sessions} selectedId={selectedId} info={backend?.info}
        onSelect={selectSession} onDelete={setPendingDelete} disabled={sensitiveAction} />
      <main className="workspace">
        {backend && <div className="demo-warning" role="status">
          <AlertTriangle aria-hidden="true" size={15} />
          {experimental ? "TXT expérimental — utilisez uniquement des documents synthétiques, sans données client." : "Mode démonstration — aucune anonymisation réelle"}
        </div>}

        <section className="document-panel" aria-labelledby="protect">
          <h1 id="protect">{experimental ? "1. Pseudonymiser un TXT" : "1. Protéger un document"}</h1>
          {experimental && <p className={model.state === "failed" ? "feedback error" : "feedback"}
            role={model.state === "failed" ? "alert" : "status"}>
            {model.state === "failed" ? messageFor(model.error, "Impossible de démarrer le moteur local.", true)
              : model.state === "ready" ? "Moteur local prêt · CPU"
                : model.state === "downloading" ? "Téléchargement de GLiNER…" : "Vérification et chargement du moteur local…"}
          </p>}
          {experimental && model.state === "downloading" && <progress aria-label="Téléchargement de GLiNER" max={model.total} value={model.received} />}
          {experimental && model.state === "failed" && <button className="button" onClick={() => void retryModel()}>Réessayer le chargement</button>}
          {browserMode && <input ref={picker} type="file" accept=".docx,.xlsx,.pptx,.txt" hidden
            aria-label="Choisir un fichier" onChange={(event) => {
              filesSelected(event.currentTarget.files);
              event.currentTarget.value = "";
            }} />}
          <button ref={dropZone} className={`drop-zone${dragging ? " dragging" : ""}`} disabled={!backend || processing || sensitiveAction || Boolean(experimental && model.state !== "ready")}
            onClick={() => browserMode ? picker.current?.click() : experimental ? void pickReview() : void runFile(() => backend!.pickFile!())}
            onDragOver={(event) => { if (browserMode && !busy) { event.preventDefault(); setDragging(true); } }}
            onDragLeave={(event) => {
              if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDragging(false);
            }}
            onDrop={(event) => {
              event.preventDefault();
              if (browserMode) filesSelected(event.dataTransfer.files);
              setDragging(false);
            }}>
            {processing ? <><LoaderCircle className="spinner" size={23} aria-hidden="true" /> {experimental ? "Ouverture et détection locale…" : "Anonymisation locale en cours…"}</> : (
              <>
                <FileUp size={25} aria-hidden="true" />
                <span>
                  <strong>{experimental ? "Glisser un fichier TXT" : "Glisser un fichier Word, Excel, PowerPoint ou TXT"}</strong>
                  <small>{experimental ? "ou cliquer pour parcourir · Word, Excel et PowerPoint indisponibles" : "ou cliquer pour parcourir (.docx, .xlsx, .pptx, .txt)"}</small>
                </span>
              </>
            )}
          </button>

          {selected && !processing && (
            <div className="result-card">
              <div className="result-title">
                <CheckCircle2 size={23} aria-hidden="true" />
                <p><strong>{selected.anonymized_filename}</strong> · {selected.masked_count} {experimental ? "substitutions validées" : "éléments simulés"}</p>
              </div>
              <div className="result-actions">
                {experimental && <button className="button primary" disabled={!hasSelection || sensitiveAction}
                  onClick={() => void fileAction("exportFile")}>Exporter le TXT</button>}
                <button className="button" disabled={experimental ? !selected.exported || !hasSelection || sensitiveAction : !backend?.info.reveal_mock_file} onClick={() => void fileAction("reveal")}>
                  <FolderOpen size={16} aria-hidden="true" /> Ouvrir le dossier
                </button>
                <button className="button" disabled={experimental ? !selected.exported || !hasSelection || sensitiveAction : !backend?.info.copy_mock_file} onClick={() => void fileAction("copyFile")}>
                  <Clipboard size={16} aria-hidden="true" /> Copier le fichier
                </button>
                {experimental && <button className="button" disabled={!hasSelection || sensitiveAction}
                  onClick={() => setPendingDelete(selected)}>Réinitialiser le dossier</button>}
              </div>
              {experimental && <p className="result-note">Revue terminée. Des informations sensibles peuvent subsister.</p>}
              {!experimental && !backend?.info.copy_mock_file && <p className="result-note">Dossier et copie de fichier indisponibles dans cet aperçu.</p>}
            </div>
          )}
          {!backend && !fileNotice && <p className="feedback" role="status">Connexion au moteur local…</p>}
          <Feedback notice={fileNotice} />
        </section>

        <section className="restore-panel" aria-labelledby="restore">
          <h2 id="restore">{experimental ? "2. Restaurer une réponse IA" : "2. Désanonymiser la réponse IA"}</h2>
          {experimental && <p className="result-note">Les dictionnaires sont conservés en mémoire. Fermer PseudoCraft supprime définitivement leur accès.</p>}
          <p className="active-dictionary">Dictionnaire actif <strong>{selected?.original_filename ?? "Aucun dossier sélectionné"}</strong></p>
          {dictionaryChanged && selected && <p className="dictionary-notice" role="status">Le dictionnaire actif a changé.</p>}
          <div className="text-grid">
            <div className="text-column">
              <label className="sr-only" htmlFor="llm-response">Réponse IA</label>
              <textarea id="llm-response" value={input} disabled={!selected} readOnly={Boolean(experimental && copying)} autoComplete="off" spellCheck={false}
                onChange={(event) => editInput(event.target.value)}
                placeholder="Coller la réponse de ChatGPT, Claude ou Gemini…" />
              <div className="inline-actions">
                <button disabled={!selected || !input || Boolean(experimental && copying)} onClick={() => editInput("")}>Effacer</button>
                {!experimental && <button disabled={!selected} onClick={() => selected && editInput(examples[selected.file_kind])}>Tester un exemple</button>}
              </div>
            </div>
            <div className="text-column">
              <div className="text-output" role="region" aria-label="Texte restauré" aria-busy={pending} tabIndex={0}>
                {result ? result.segments.map((segment, index) => segment.is_restored
                  ? <mark key={index} title={segment.original_pseudonym ?? undefined}>{segment.text}</mark>
                  : <span key={index}>{segment.text}</span>) : (
                  <p className={restoreError ? "error" : "placeholder"} role={restoreError ? "alert" : undefined}>
                    {restoreError ?? (pending ? "Restauration en cours…" : selected ? "Le texte restauré apparaîtra ici." : "Sélectionnez un dossier.")}
                  </p>
                )}
              </div>
              <p className="occurrence-count" role="status">
                {result && `${result.restored_count} occurrence${result.restored_count === 1 ? "" : "s"} restaurée${result.restored_count === 1 ? "" : "s"}`}
              </p>
            </div>
          </div>
          <div className="copy-row">
            <Feedback notice={copyNotice} />
            <button className="button primary" disabled={!result?.plain_text || !backend?.info.copy_text || copying || sensitiveAction || !hasSelection}
              onClick={() => void copyResult()}>
              {copyNotice && !copyNotice.error ? <Check size={17} aria-hidden="true" /> : <Clipboard size={17} aria-hidden="true" />}
              Copier le résultat
            </button>
          </div>
        </section>
      </main>
      {review && !pendingDelete && <ReviewDialog key={review.token} draft={review} busy={reviewBusy} error={reviewError}
        onClose={() => void finishReview()} onApprove={(edits) => void finishReview(edits)} />}
      {pendingDelete && <ConfirmDelete session={pendingDelete} experimental={Boolean(experimental)} busy={deleting} error={deleteError}
        onClose={closeDelete} onConfirm={() => void deleteConfirmed(pendingDelete)} />}
    </div>
  );
}
