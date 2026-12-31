import { lazy, Suspense, useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { AlertTriangle, Check, CheckCircle2, Clipboard, FileUp, FolderOpen, LoaderCircle } from "lucide-react";
import examples from "../../../tests/fixtures/examples.json";
import icone from "./assets/icone.svg";
import { ConfirmDelete } from "./components/ConfirmDelete";
import { CaseWorkspace } from "./CaseWorkspace";
import { Sidebar } from "./components/Sidebar";
import { ThemeChoice } from "./components/ThemeChoice";
import { WordRestore, type WordActions } from "./components/WordRestore";
import { wordDemo } from "./lib/wordDemo";
import { useRestoration } from "./hooks/useRestoration";
import { isTauri } from "@tauri-apps/api/core";
import { connectBackend, messageFor } from "./lib/backend";
import type { BackendConnection, NativeDropEvent, SessionSummary, WordResult, WorkspaceBackend } from "./types/workspace";

// Recordings: only in a build made with them, and left out of the bundle otherwise.
const AudioLayer = import.meta.env.VITE_AUDIO === "1" ? lazy(() => import("./audio/AudioLayer")) : null;

type Notice = { text: string; error?: boolean };

function Feedback({ notice }: { notice: Notice | null }) {
  return notice && <p className={notice.error ? "feedback error" : "feedback"} role={notice.error ? "alert" : "status"}>{notice.text}</p>;
}

export function App({ connect = connectBackend }: { connect?: () => Promise<BackendConnection> }) {
  const [connection, setConnection] = useState<BackendConnection | null>(null);
  const [language, setLanguage] = useState<"fr" | "en">("fr");
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    void connect().then((backend) => {
      if (active) setConnection(backend);
    }).catch((failure) => {
      if (active) setError(messageFor(failure, "Impossible de connecter le moteur local. Relancez PseudoCraft."));
    });
    return () => { active = false; };
  }, [connect]);

  if (!connection) return <main className="startup-screen">
    <div className="startup-card"><img className="brand-mark" src={icone} alt="" />
      <p className="eyebrow">Atelier de confidentialité</p><h1>PseudoCraft</h1>
      {error ? <Feedback notice={{ text: error, error: true }} /> : <p role="status">Connexion à PseudoCraft…</p>}
    </div>
  </main>;
  if ("cases" in connection) return <>
    <CaseWorkspace backend={connection.cases} info={connection.info} onLanguage={setLanguage} />
    {AudioLayer && isTauri() && <Suspense fallback={null}><AudioLayer language={language} /></Suspense>}
  </>;
  return <DemoWorkspace connection={connection} />;
}

const demoActions: WordActions = {
  pick: () => Promise.resolve(wordDemo),
  save: () => Promise.resolve({ remaining: [], conflicts: 0 }),
  reveal: () => Promise.reject("folder_unavailable"),
};

function DemoWorkspace({ connection }: { connection: WorkspaceBackend }) {
  const [backend, setBackend] = useState<WorkspaceBackend | null>(null);
  const writingRef = useRef(false);
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [selectedId, setSelectedId] = useState("");
  const [input, setInput] = useState("");
  const [word, setWord] = useState<WordResult | null>(null);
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
  const processing = busy || nativeJobs > 0;
  const selected = sessions.find((session) => session.id === selectedId);
  const browserMode = backend?.info.mode === "browser_preview";
  const restore = useCallback((text: string) => backend!.deanonymize(selectedId, text), [backend, selectedId]);
  const { result, error: restoreError, pending } = useRestoration(backend && selectedId ? restore : null, input);

  function resetCopy() {
    copyRevision.current++;
    setCopyNotice(null);
    setCopying(false);
  }

  function selectSession(id: string) {
    if (id === currentSelection.current) return;
    currentSelection.current = id;
    fileRevision.current++;
    setSelectedId(id);
    setDictionaryChanged(Boolean(currentInput.current));
    setFileNotice(null);
    resetCopy();
  }

  function addSession(session: SessionSummary) {
    setSessions((previous) => [session, ...previous.filter(({ id }) => id !== session.id)]);
  }

  useEffect(() => {
    let mounted = true;
    void (async () => {
      try {
        const entries = await connection.listSessions();
        if (!mounted) return;
        setSessions(entries);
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
  }, [connection]);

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
        selectSession(sessions.find(({ id }) => id !== session.id)?.id ?? "");
        requestAnimationFrame(() => dropZone.current?.focus());
      }
      setPendingDelete(null);
    } catch (error) {
      setDeleteError(messageFor(error, "Impossible de supprimer ce dossier."));
    } finally {
      deletingRef.current = false;
      setDeleting(false);
    }
  }

  async function fileAction(action: "reveal" | "copyFile") {
    if (!backend || !selected || writingRef.current) return;
    const revision = fileRevision.current;
    writingRef.current = true;
    setFileNotice(null);
    try {
      await backend[action](selected.id);
      if (fileRevision.current === revision) setFileNotice({
        text: action === "copyFile" ? "Fichier de démonstration copié dans le presse-papiers." : "Dossier de démonstration ouvert.",
      });
    } catch (error) {
      if (fileRevision.current === revision) setFileNotice({
        text: messageFor(error, action === "copyFile" ? "Impossible de copier le fichier." : "Impossible d’ouvrir le dossier."),
        error: true,
      });
    } finally {
      writingRef.current = false;
    }
  }

  async function copyResult() {
    if (!backend || !selected || !result || copying) return;
    const revision = ++copyRevision.current;
    setCopying(true);
    setCopyNotice(null);
    try {
      await backend.copyText(selected.id, input);
      if (copyRevision.current === revision) setCopyNotice({ text: "Résultat copié." });
    } catch (error) {
      if (copyRevision.current === revision) setCopyNotice({
        text: messageFor(error, "Impossible de copier dans le presse-papiers."), error: true,
      });
    } finally {
      if (copyRevision.current === revision) setCopying(false);
    }
  }

  return (
    <div className="shell" onDragOver={(event) => event.preventDefault()} onDrop={(event) => event.preventDefault()}>
      <Sidebar entries={sessions.map((session) => ({
        id: session.id, name: session.original_filename, kind: session.file_kind,
        date: session.created_at, caption: `${session.masked_count} simulés`,
      }))} selectedId={selectedId} info={backend?.info} onSelect={selectSession}
        onDelete={(id) => setPendingDelete(sessions.find((session) => session.id === id) ?? null)} disabled={false} />
      <main className="workspace">
        {backend && <div className="demo-warning" role="status">
          <AlertTriangle aria-hidden="true" size={15} />
          Mode démonstration — aucune anonymisation réelle
        </div>}
        <ThemeChoice />

        <section className="document-panel" aria-labelledby="protect">
          <h1 id="protect">1. Protéger un document</h1>
          {browserMode && <input ref={picker} type="file" accept=".docx,.xlsx,.pptx,.txt" hidden
            aria-label="Choisir un fichier" onChange={(event) => {
              filesSelected(event.currentTarget.files);
              event.currentTarget.value = "";
            }} />}
          <button ref={dropZone} className={`drop-zone${dragging ? " dragging" : ""}`} disabled={!backend || processing}
            onClick={() => browserMode ? picker.current?.click() : void runFile(() => backend!.pickFile!())}
            onDragOver={(event) => { if (browserMode && !busy) { event.preventDefault(); setDragging(true); } }}
            onDragLeave={(event) => {
              if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDragging(false);
            }}
            onDrop={(event) => {
              event.preventDefault();
              if (browserMode) filesSelected(event.dataTransfer.files);
              setDragging(false);
            }}>
            {processing ? <><LoaderCircle className="spinner" size={23} aria-hidden="true" /> Anonymisation locale en cours…</> : (
              <>
                <FileUp size={25} aria-hidden="true" />
                <span>
                  <strong>Glisser un fichier Word, Excel, PowerPoint ou TXT</strong>
                  <small>ou cliquer pour parcourir (.docx, .xlsx, .pptx, .txt)</small>
                </span>
              </>
            )}
          </button>

          {selected && !processing && (
            <div className="result-card">
              <div className="result-title">
                <CheckCircle2 size={23} aria-hidden="true" />
                <p><strong>{selected.anonymized_filename}</strong> · {selected.masked_count} éléments simulés</p>
              </div>
              <div className="result-actions">
                <button className="button" disabled={!backend?.info.reveal_mock_file} onClick={() => void fileAction("reveal")}>
                  <FolderOpen size={16} aria-hidden="true" /> Ouvrir le dossier
                </button>
                <button className="button" disabled={!backend?.info.copy_mock_file} onClick={() => void fileAction("copyFile")}>
                  <Clipboard size={16} aria-hidden="true" /> Copier le fichier
                </button>
              </div>
              {!backend?.info.copy_mock_file && <p className="result-note">Dossier et copie de fichier indisponibles dans cet aperçu.</p>}
            </div>
          )}
          {!backend && !fileNotice && <p className="feedback" role="status">Connexion au moteur local…</p>}
          <Feedback notice={fileNotice} />
        </section>

        <section className="restore-panel" aria-labelledby="restore">
          <h2 id="restore">2. Retrouver les vrais noms</h2>
          <p className="active-dictionary">Dictionnaire actif <strong>{selected?.original_filename ?? "Aucun dossier sélectionné"}</strong></p>
          {dictionaryChanged && selected && <p className="dictionary-notice" role="status">Le dictionnaire actif a changé.</p>}
          <div className="text-grid">
            <div className="text-column">
              <label className="sr-only" htmlFor="llm-response">Réponse IA</label>
              <textarea id="llm-response" value={input} disabled={!selected} autoComplete="off" spellCheck={false}
                onChange={(event) => editInput(event.target.value)}
                placeholder="Coller la réponse de ChatGPT, Claude ou Gemini…" />
              <div className="inline-actions">
                <button disabled={!selected || !input} onClick={() => editInput("")}>Effacer</button>
                <button disabled={!selected} onClick={() => selected && editInput(examples[selected.file_kind])}>Tester un exemple</button>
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
            <button className="button primary" disabled={!result?.plain_text || !backend?.info.copy_text || copying}
              onClick={() => void copyResult()}>
              {copyNotice && !copyNotice.error ? <Check size={17} aria-hidden="true" /> : <Clipboard size={17} aria-hidden="true" />}
              Copier le résultat
            </button>
          </div>
          {browserMode && <>
            <p className="dictionary-notice">Démonstration : le document Word ci-dessous est un exemple inventé.</p>
            <WordRestore actions={demoActions} result={word} onResult={setWord} disabled={!selected} />
          </>}
        </section>
      </main>
      {pendingDelete && <ConfirmDelete name={pendingDelete.original_filename} busy={deleting} error={deleteError}
        onClose={closeDelete} onConfirm={() => void deleteConfirmed(pendingDelete)} />}
    </div>
  );
}
