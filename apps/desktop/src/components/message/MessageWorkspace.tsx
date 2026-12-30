/**
 * "Écrire à l'IA": the user writes with the real names, the native side
 * replaces them, and only what it verified can be copied. The text stays in
 * this screen's memory: it is stored nowhere.
 */
import "../names/names-review.css";
import "./message.css";
import { useEffect, useRef, useState } from "react";
import { LoaderCircle } from "lucide-react";
import { messageFor } from "../../lib/backend";
import type { Language } from "../../lib/textes";
import { textes } from "../../lib/textes";
import { textesMessage } from "../../lib/textesMessage";
import type { CaseBackend, CaseSelection, CaseView, MessageAnswer, PreparedMessage } from "../../types/workspace";
import { MessageResult, type Choices } from "./MessageResult";

const MODEL_ERRORS = ["model_missing", "nemo_model_missing", "model_invalid"];
const noChoices = (): Choices => ({ gestures: [], left: new Set() });

/** What outlives the screen while its case stays open: in memory only. */
export interface MessageMemory {
  input: string;
  answers: MessageAnswer[];
  choices: Choices;
  header: boolean;
  /** The text last copied. */
  copied: string | null;
}
export const newMessage = (): MessageMemory =>
  ({ input: "", answers: [], choices: noChoices(), header: true, copied: null });

export function MessageWorkspace({ memory, active, backend, language, shown, disabled, onBusy, onInstall, onRestore, onCopied, onUnsaved }: {
  memory: MessageMemory;
  active: CaseView;
  backend: CaseBackend;
  language: Language;
  /** The screen keeps its text while another page of the case is shown. */
  shown: boolean;
  disabled: boolean;
  /** One processing at a time with the documents. */
  onBusy<T>(work: () => Promise<T>): Promise<T | null>;
  onInstall(): void;
  onRestore(): void;
  /** New correspondences were saved in the case. */
  onCopied(): void;
  /** There is a text which was not copied. */
  onUnsaved(unsaved: boolean): void;
}) {
  const texts = textesMessage[language];
  const selection: CaseSelection = active.selection;
  const [input, setInput] = useState(memory.input);
  const [prepared, setPrepared] = useState<{ text: string; value: PreparedMessage } | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [error, setError] = useState<{ text: string; install?: boolean } | null>(null);
  const [copied, setCopied] = useState<string | null>(memory.copied);
  const [header, setHeader] = useState(memory.header);
  /** The review whose correspondences are saved: it cannot change any more. */
  const [saved, setSaved] = useState<string | null>(null);
  const [changed, setChanged] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  const token = useRef<string | null>(null);
  const running = useRef(false);
  /** The native work which the progress events name, to stop it. */
  const job = useRef<number | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const cancelAsked = useRef(false);

  const unsaved = input.trim() !== "" && copied !== input;
  useEffect(() => { onUnsaved(unsaved); }, [unsaved]);
  memory.input = input;
  memory.header = header;
  memory.copied = copied;

  /** The native review of a message never outlives the screen. */
  function drop() {
    const open = token.current;
    token.current = null;
    setPrepared(null);
    if (open) void backend.cancel(selection, open).catch(() => {});
  }
  useEffect(() => {
    if (!shown) drop();
    else field.current?.focus();
  }, [shown]);
  useEffect(() => () => {
    if (token.current) void backend.cancel(selection, token.current).catch(() => {});
  }, []);

  /** The same text once more, with the same answers and choices. */
  function again(text: string, moved = true) {
    if (moved) setChanged(true);
    token.current = null;
    setPrepared(null);
    // Once the current work has released the screen.
    setTimeout(() => void prepare(text), 0);
  }

  function cancelPreparation() {
    cancelAsked.current = true;
    setCancelling(true);
    if (job.current !== null) void backend.cancelImport(selection, job.current).catch(() => {});
  }

  useEffect(() => {
    if (!preparing) return;
    let watching = true;
    const subscription = backend.onImportProgress?.(event => {
      if (!watching || event.selection.caseId !== selection.caseId || job.current === event.importId) return;
      job.current = event.importId;
      // Asked before the work said its name.
      if (cancelAsked.current) void backend.cancelImport(selection, event.importId).catch(() => {});
    });
    void subscription?.catch(() => {});
    return () => { watching = false; void subscription?.then(unlisten => unlisten(), () => {}); };
  }, [preparing]);

  async function prepare(text: string) {
    if (running.current || !backend.prepareMessage || !text.trim()) return;
    running.current = true;
    setPreparing(true);
    job.current = null;
    cancelAsked.current = false;
    setCancelling(false);
    setError(null);
    setCopied(null);
    try {
      const value = await onBusy(async () => {
        try {
          return await backend.prepareMessage!(selection, text, memory.answers);
        } catch (failure) {
          // Stopped by the user: nothing to report.
          if (failure === "import_cancelled") return null;
          const model = typeof failure === "string" && MODEL_ERRORS.includes(failure);
          setError(model ? { text: texts.missing, install: true }
            : { text: failure === "text_too_large" ? texts.tooLong : messageFor(failure, texts.failed, true, language) });
          return null;
        }
      });
      if (!value) {
        token.current = null;
        setPrepared(null);
        return;
      }
      token.current = value.review.token;
      setPrepared({ text, value });
    } finally {
      running.current = false;
      setPreparing(false);
    }
  }

  function start() {
    setChanged(false);
    // What was chosen for another text is chosen again for this one.
    void prepare(input);
  }

  function reset() {
    drop();
    memory.answers = [];
    memory.choices = noChoices();
    setInput("");
    setCopied(null);
    setError(null);
    setChanged(false);
    field.current?.focus();
  }

  async function copy(edits: Parameters<NonNullable<CaseBackend["copyMessage"]>>[2], stamp: string) {
    const current = prepared;
    if (!current || !backend.copyMessage || current.text !== input) return;
    setError(null);
    await onBusy(async () => {
      try {
        await backend.copyMessage!(selection, current.value.review.token, edits,
          [...memory.choices.left], stamp, header ? language : null);
        setSaved(current.value.review.token);
        setCopied(current.text);
        setChanged(false);
        onCopied();
      } catch (failure) {
        if (failure === "stale_revision" || failure === "review_expired") {
          again(current.text);
        } else {
          setError({ text: `${messageFor(failure, texts.failed, true, language)} ${texts.notCopied}` });
        }
      }
    });
  }

  const stale = prepared !== null && prepared.text !== input;

  return <section className="restore-panel message-panel" aria-labelledby="message-heading" hidden={!shown}>
    <h2 id="message-heading" tabIndex={-1}>{texts.title}</h2>
    <p className="panel-lead">{texts.lead}</p>
    <p className="active-dictionary">{language === "fr" ? "Dossier" : "Case"} <strong>{active.case.name}</strong></p>
    <div className={`message-grid${prepared && !stale && hasQuestions(prepared.value) ? " asking" : ""}`}>
      <form className="text-column message-write" onSubmit={event => { event.preventDefault(); start(); }}>
        <label className="text-label" htmlFor="message-text">{texts.input}</label>
        <textarea id="message-text" ref={field} value={input} readOnly={preparing || disabled} autoComplete="off" spellCheck={false}
          placeholder={texts.placeholder} onChange={event => { setInput(event.target.value); setError(null); }}
          onKeyDown={event => {
            if (event.key === "Enter" && event.ctrlKey) { event.preventDefault(); start(); }
          }} />
        <div className="copy-row">
          {preparing ? <button type="button" className="button" disabled={cancelling} onClick={cancelPreparation}>{texts.cancel}</button>
            : input !== "" && <button type="button" className="button" disabled={disabled} onClick={reset}>{texts.again}</button>}
          <button type="submit" className="button primary" aria-keyshortcuts="Control+Enter"
            disabled={disabled || preparing || !input.trim() || (prepared !== null && !stale)}>
            {preparing ? <><LoaderCircle className="spinner" size={17} aria-hidden="true" /> {texts.preparing}</> : texts.prepare}
          </button>
        </div>
      </form>
      {prepared ? <MessageResult key={prepared.value.review.token} backend={backend} selection={selection} language={language}
        message={prepared.value} stale={stale} busy={disabled || preparing} choices={memory.choices}
        header={header} onHeader={value => { setHeader(value); setCopied(null); }}
        saved={saved === prepared.value.review.token} onAgain={moved => again(prepared.text, moved)}
        onAnswer={answer => {
          memory.answers = [...memory.answers.filter(({ id }) => id !== answer.id), answer];
          void prepare(prepared.text);
        }}
        copied={copied === input} changed={changed} onCopy={copy} onChange={() => setCopied(null)}
        onRestore={onRestore} />
        : <div className="text-column message-result">
          <p className="text-label">{texts.output}</p>
          <div className="text-output" role="region" aria-label={texts.output} aria-busy={preparing} tabIndex={0}>
            <p className="placeholder">{preparing ? texts.preparing : texts.empty}</p>
          </div>
        </div>}
    </div>
    {error && <p className="feedback error" role="alert">{error.text}
      {error.install && <> <button type="button" className="button" onClick={onInstall}>{textes[language].models.open}</button></>}
    </p>}
  </section>;
}

function hasQuestions(message: PreparedMessage) {
  return message.questions.length > 0 || message.suspects.length > 0
    || message.review.names?.names.some(name => name.status === "ask")
    || (message.review.identifierReviews?.length ?? 0) > 0;
}
