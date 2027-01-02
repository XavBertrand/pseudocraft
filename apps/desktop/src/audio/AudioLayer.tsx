import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { messageFor } from "../lib/backend";
import { AudioInstall } from "./AudioInstall";
import { AudioReview } from "./AudioReview";
import { AudioSetup } from "./AudioSetup";
import { Dialog } from "./Dialog";
import { nativeAudio } from "./backend";
import { EDIT_TRANSCRIPT, MODELS_CHANGED, RECORDING_SCREEN, REVIEW_OPENED, type EditTranscript } from "./events";
import { accepted, change, draftOf, type Change, type Draft } from "./draft";
import { audioTexts, type AudioLanguage } from "./texts";
import { minutesLeft } from "./time";
import type { AudioBackend, AudioStatus, Transcript } from "./types";
import "./audio.css";

/** What a draft says, to tell whether it differs. */
const written = (draft: Draft) => JSON.stringify(accepted(draft));

/** A busy workspace answers again within a few seconds, or something is wrong. */
const BUSY_TRIES = 10;

/**
 * The recording screens, beside the workspace. It only ever shows what the
 * native side says belongs to the open dossier.
 */
export default function AudioLayer({ backend = nativeAudio, every = 1000, language = "fr" }: {
  backend?: AudioBackend;
  /** How often the state is asked: opening another dossier is not announced. */
  every?: number;
  /** The language of the application. */
  language?: AudioLanguage;
}) {
  const [status, setStatus] = useState<AudioStatus | null>(null);
  const [known, setKnown] = useState<{ caseId: string; names: string[] } | null>(null);
  const [loaded, setLoaded] = useState<{ caseId: string; transcript: Transcript } | null>(null);
  const [open, setOpen] = useState(false);
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const [listening, setListening] = useState<{ key: number; waiting: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [accepting, setAccepting] = useState(false);
  /** The transcript is open again, over its names review. */
  const [editing, setEditing] = useState<(EditTranscript & { recording: "present" | "missing" | "changed" }) | null>(null);
  /** The draft the open review was made from, by transcript. */
  const applied = useRef<Record<string, Draft>>({});
  const applying = useRef(false);
  /** Corrections which could not be kept: their text, unless its dossier is gone. */
  const [gone, setGone] = useState<{ caseId: string; text: string } | null>(null);
  /** Asked here, until the native side reports how far it is. */
  const [installAsked, setInstallAsked] = useState(false);
  const sound = useRef<{ context: AudioContext; source: AudioBufferSourceNode | null } | null>(null);
  const request = useRef(0);
  const t = audioTexts[language];
  /** Why the recordings cannot be followed. Never silent. */
  const [problem, setProblem] = useState<unknown>(null);
  const asked = useRef(0);
  const answered = useRef(0);
  const busy = useRef(0);
  const report = useCallback((failure: unknown) => setProblem(failure ?? "failed"), []);

  /** Silences what is heard; the decoded sound stays for the next listening. */
  const silence = useCallback(() => {
    request.current++;
    if (sound.current) {
      if (sound.current.source) {
        sound.current.source.onended = null;
        sound.current.source.stop();
      }
      void sound.current.context.close();
      sound.current = null;
    }
    setListening(null);
  }, []);

  const refresh = useCallback(async () => {
    const mine = ++asked.current;
    try {
      const next = await backend.status();
      // An earlier question answered late must not undo a later one.
      if (mine < answered.current) return;
      answered.current = mine;
      busy.current = 0;
      setStatus(next);
      setProblem(null);
    } catch (failure) {
      if (mine < answered.current) return;
      // Only a real "busy" is waited out, and not for ever.
      if (failure === "busy" && ++busy.current < BUSY_TRIES) return;
      report(failure);
    }
  }, [backend, report]);

  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), every);
    const listener = backend.onChange(() => void refresh());
    void listener.catch(report);
    return () => {
      clearInterval(timer);
      void listener.then((unlisten) => unlisten(), () => {});
    };
  }, [backend, every, refresh, report]);

  useEffect(() => silence, [silence]);

  const caseId = status?.caseId ?? null;
  const here = status?.here ?? null;
  const chosen = here?.kind === "chosen" ? caseId : null;
  const ready = here?.kind === "ready" ? here.id : null;
  const missing = here?.kind === "chosen" ? here.install ?? null : null;

  // A newly chosen recording asks for its names.
  useEffect(() => {
    setKnown(null);
    if (!chosen) return;
    let current = true;
    setError(null);
    void backend.knownNames(chosen).then((names) => {
      if (current) setKnown({ caseId: chosen, names });
    }, () => {
      if (!current) return;
      setKnown({ caseId: chosen, names: [] });
      setError(audioTexts[language].namesFailed);
    });
    return () => { current = false; };
    // Changing the language must not read the names again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [backend, chosen]);

  // A transcript is shown once when it arrives; leaving its dossier drops it.
  useEffect(() => {
    silence();
    setLoaded(null);
    setError(null);
    if (!caseId || ready === null) return;
    let current = true;
    void backend.transcript(caseId).then((transcript) => {
      if (!current) return;
      setLoaded({ caseId, transcript });
      setOpen(true);
    }, (failure) => { if (current) report(failure); });
    return () => { current = false; };
  }, [backend, caseId, ready, silence, report]);

  const reviewingNow = Boolean(status?.reviewing);

  useEffect(() => {
    const listener = (event: Event) => {
      const asked = (event as CustomEvent<EditTranscript>).detail;
      const { caseId, t } = current.current;
      if (!caseId) return;
      setError(null);
      void backend.edit(caseId, asked.token).then(async (found) => {
        setEditing({ ...asked, recording: found.recording });
        setOpen(true);
        await refresh();
      }, (failure) => setError(messageFor(failure, t.failed, true, language)));
    };
    window.addEventListener(EDIT_TRANSCRIPT, listener);
    return () => window.removeEventListener(EDIT_TRANSCRIPT, listener);
  }, [backend, refresh, language]);

  // While a transcript is read, its sound is decoded ahead and held; closing
  // the reading, whatever closes it, ends the process and forgets the sound.
  const reading = open && (!status?.reviewing || editing?.recording === "present") && loaded && loaded.caseId === caseId && loaded.transcript.id === ready
    ? `${caseId}:${ready}` : null;
  useEffect(() => {
    if (!reading || !caseId) return;
    let current = true;
    void backend.prepare(caseId).catch((failure) => {
      // Stopped by the user or by closing: nothing went wrong.
      if (current && failure !== "import_cancelled") setError(messageFor(failure, audioTexts[language].playFailed, true, language));
    });
    return () => {
      current = false;
      silence();
      void backend.closeListening().catch(report);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [backend, caseId, reading, silence, report]);

  // Never what was loaded for another dossier, even for one render.
  const shown = loaded && loaded.caseId === caseId && loaded.transcript.id === ready ? loaded.transcript : null;
  const key = shown ? `${caseId}:${shown.id}` : "";
  const draft = shown ? drafts[key] ?? draftOf(shown) : null;
  const changed = useMemo(() => Boolean(editing && shown && draft)
    && written(draft!) !== written(applied.current[key] ?? draftOf(shown!)), [editing, shown, draft, key]);

  // The review which asked is gone, or the transcript itself: so is what was
  // opened over it, and never without a word about what was typed.
  const typed = useRef<{ caseId: string; text: string } | null>(null);
  const onScreen = Boolean(editing && shown && open);
  if (onScreen) {
    typed.current = changed
      ? { caseId: caseId!, text: accepted(draft!).paragraphs.map(({ text }) => text ?? "").join("\n\n") } : null;
  }
  const opened = useRef(false);
  useEffect(() => {
    if (!editing) {
      opened.current = false;
      typed.current = null;
      return;
    }
    if (accepting) return;
    if (onScreen) opened.current = true;
    if (reviewingNow && (onScreen || !opened.current)) return;
    if (typed.current) setGone(typed.current);
    setEditing(null);
    setOpen(false);
  }, [editing, reviewingNow, onScreen, accepting]);

  // Stable, so that only the paragraph which changes is drawn again.
  const current = useRef({ key, shown, draft, caseId, t, editing });
  current.current = { key, shown, draft, caseId, t, editing };
  const edit = useCallback((action: Change) => {
    const { key, shown } = current.current;
    if (!shown) return;
    setDrafts((all) => ({ ...all, [key]: change(all[key] ?? draftOf(shown), action) }));
  }, []);

  const listen = useCallback(async (paragraph: number | null) => {
    silence();
    setError(null);
    const { draft, caseId, t } = current.current;
    if (paragraph === null) {
      void backend.stopListening().catch(report);
      return;
    }
    const block = draft?.blocks.find((block) => block.key === paragraph);
    if (!block || !caseId) return;
    const mine = ++request.current;
    setListening({ key: paragraph, waiting: true });
    try {
      const context = new AudioContext();
      sound.current = { context, source: null };
      let from = block.startMs;
      // The native side hands out two minutes at most: go on to the next ones.
      while (from < block.endMs) {
        const bytes = await backend.play(caseId, from, block.endMs);
        if (request.current !== mine) return;
        const samples = new Int16Array(bytes);
        if (!samples.length) break;
        const buffer = context.createBuffer(1, samples.length, 16_000);
        buffer.getChannelData(0).set(Float32Array.from(samples, (sample) => sample / 32_768));
        const source = context.createBufferSource();
        source.buffer = buffer;
        source.connect(context.destination);
        setListening({ key: paragraph, waiting: false });
        sound.current = { context, source };
        await new Promise((ended) => {
          source.onended = ended;
          source.start();
        });
        if (request.current !== mine) return;
        from += Math.ceil(samples.length / 16);
      }
      silence();
    } catch (failure) {
      if (request.current !== mine) return;
      silence();
      setError(messageFor(failure, t.playFailed, true));
    }
  }, [backend, silence, report]);
  /** Leaves the reading; what was typed stays in its draft. */
  function comeBack() {
    setOpen(false);
    setEditing(null);
  }
  /** Back to the names, the transcript as the review has it. */
  function discardChanges() {
    const { shown, key } = current.current;
    if (!shown) return;
    setDrafts((all) => ({ ...all, [key]: applied.current[key] ?? draftOf(shown) }));
    comeBack();
  }
  async function accept() {
    const { draft, shown, caseId, key, t, editing } = current.current;
    // A second click while the first is at work does nothing.
    if (!draft || !shown || !caseId || applying.current) return;
    applying.current = true;
    silence();
    setError(null);
    setAccepting(true);
    const { paragraphs, names } = accepted(draft);
    try {
      const review = await backend.accept(caseId, shown.id, paragraphs, names,
        editing ? { token: editing.token, decisions: editing.decisions } : undefined);
      applied.current[key] = { ...draft, past: [], typing: null, joined: null };
      setEditing(null);
      // The transcript and its corrections wait behind the review.
      setOpen(false);
      window.dispatchEvent(new CustomEvent(REVIEW_OPENED, { detail: review }));
      await refresh();
    } catch (failure) {
      setError(messageFor(failure, t.failed, true, language));
    } finally {
      applying.current = false;
      setAccepting(false);
    }
  }
  async function install() {
    const { t } = current.current;
    setError(null);
    setInstallAsked(true);
    window.dispatchEvent(new CustomEvent(MODELS_CHANGED));
    try {
      await backend.install();
    } catch (failure) {
      // Stopped by the user: nothing went wrong.
      if (failure !== "model_install_cancelled") setError(messageFor(failure, t.installFailed, true, language));
    } finally {
      await refresh();
      setInstallAsked(false);
      window.dispatchEvent(new CustomEvent(MODELS_CHANGED));
    }
  }
  const onListen = useCallback((paragraph: number | null) => void listen(paragraph), [listen]);

  const onScreenNow = Boolean(chosen || gone || (draft && open && (!reviewingNow || editing)));
  useEffect(() => {
    window.dispatchEvent(new CustomEvent(RECORDING_SCREEN, { detail: onScreenNow }));
    return () => { window.dispatchEvent(new CustomEvent(RECORDING_SCREEN, { detail: false })); };
  }, [onScreenNow]);

  const trouble = problem === null ? null : messageFor(problem, t.unavailable, true, language);
  if (!status) {
    return trouble ? <aside className="audio-card" aria-label={t.recording}>
      <p className="feedback error" role="alert">{trouble}</p>
    </aside> : null;
  }

  const act = (work: Promise<unknown>) => {
    setError(null);
    void work.then(refresh, (failure) => setError(messageFor(failure, t.failed, true, language)));
  };
  const running = status.running;
  const left = running ? minutesLeft(running) : null;
  const reviewing = Boolean(status.reviewing);
  const card = running || here?.kind === "ready" || here?.kind === "refused" || status.readyElsewhere.length > 0
    || trouble || error;

  return <>
    {card && !reviewing && !(shown && open) && <aside className="audio-card" aria-label={t.recording}>
      {running && <section>
        <p role="status"><strong>{running.here ? t.running : t.runningFor(running.caseName)}</strong></p>
        <p>{t.stages[running.stage ?? "preparing"]}{left !== null && ` · ${t.remaining(left)}`}</p>
        <progress aria-label={t.stages[running.stage ?? "preparing"]}
          {...(running.stage && running.totalMs ? { value: running.doneMs, max: running.totalMs } : {})} />
        <button type="button" className="button" onClick={() => act(backend.cancel())}>{t.cancelTranscription}</button>
      </section>}
      {here?.kind === "ready" && <section>
        <p role="status">{t.ready}</p>
        <button type="button" className="button primary" onClick={() => setOpen(true)}>{t.read}</button>
      </section>}
      {here?.kind === "refused" && <section role="alert">
        <p><strong>{t.refused}</strong></p>
        <p>{t.refusals[here.code] ?? here.message}</p>
        <button type="button" className="button" onClick={() => act(backend.discard(caseId!))}>{t.close}</button>
      </section>}
      {status.readyElsewhere.map((name, index) => <section key={index}><p role="status">{t.readyElsewhere(name)}</p></section>)}
      {trouble && <p className="feedback error" role="alert">{trouble}</p>}
      {error && !open && <p className="feedback error" role="alert">{error}</p>}
    </aside>}
    {chosen && missing !== null && <AudioInstall t={t} bytes={missing} error={error ?? trouble}
      progress={status.installing ?? (installAsked ? { received: 0, total: 0 } : null)}
      onInstall={() => void install()} onStop={() => void backend.cancelInstall().catch(report)}
      onCancel={() => act(backend.discard(chosen))} />}
    {chosen && missing === null && <AudioSetup key={chosen} t={t} known={known?.caseId === chosen ? known.names : null} error={error ?? trouble}
      onStart={(names) => act(backend.start(chosen, names))} onCancel={() => act(backend.discard(chosen))} />}
    {draft && open && (!reviewing || editing) && <AudioReview key={key} t={t} draft={draft} change={edit} listening={listening} error={error}
      accepting={accepting} onAccept={() => void accept()} editing={editing}
      changed={changed} onDiscardChanges={discardChanges} onListen={onListen} onLater={comeBack}
      onDiscard={() => { silence(); act(backend.discard(caseId!)); }} />}
    {gone && <Dialog title={t.goneTitle} onClose={() => setGone(null)}>
      <p role="alert">{gone.caseId === caseId ? t.goneNote : t.goneElsewhere}</p>
      {gone.caseId === caseId && <textarea className="audio-gone" readOnly aria-label={t.goneText} value={gone.text} />}
      <div className="audio-actions">
        <button type="button" className="button primary" onClick={() => setGone(null)}>{t.close}</button>
      </div>
    </Dialog>}
  </>;
}
