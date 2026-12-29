import { useCallback, useEffect, useRef, useState } from "react";
import { AudioReview } from "./AudioReview";
import { AudioSetup } from "./AudioSetup";
import { nativeAudio } from "./backend";
import { change, draftOf, type Change, type Draft } from "./draft";
import { audioTexts, type AudioLanguage } from "./texts";
import { minutesLeft } from "./time";
import type { AudioBackend, AudioStatus, Transcript } from "./types";
import "./audio.css";

/**
 * The recording screens, beside the workspace. It only ever shows what the
 * native side says belongs to the open dossier.
 */
export default function AudioLayer({ backend = nativeAudio, every = 1000, initialLanguage = "fr" }: {
  backend?: AudioBackend;
  /** How often the state is asked: opening another dossier is not announced. */
  every?: number;
  initialLanguage?: AudioLanguage;
}) {
  const [status, setStatus] = useState<AudioStatus | null>(null);
  const [language, setLanguage] = useState(initialLanguage);
  const [known, setKnown] = useState<{ caseId: string; names: string[] } | null>(null);
  const [loaded, setLoaded] = useState<{ caseId: string; transcript: Transcript } | null>(null);
  const [open, setOpen] = useState(false);
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const [listening, setListening] = useState<{ key: number; waiting: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const sound = useRef<{ context: AudioContext; source: AudioBufferSourceNode | null } | null>(null);
  const request = useRef(0);
  const t = audioTexts[language];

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
    try {
      setStatus(await backend.status());
    } catch {
      // The workspace is busy: the next tick asks again.
    }
  }, [backend]);

  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), every);
    const listener = backend.onChange(() => void refresh());
    void listener.catch(() => {});
    return () => {
      clearInterval(timer);
      void listener.then((unlisten) => unlisten(), () => {});
    };
  }, [backend, every, refresh]);

  useEffect(() => silence, [silence]);

  const caseId = status?.caseId ?? null;
  const here = status?.here ?? null;
  const chosen = here?.kind === "chosen" ? caseId : null;
  const ready = here?.kind === "ready" ? here.id : null;

  // A newly chosen recording asks for its names.
  useEffect(() => {
    setKnown(null);
    if (!chosen) return;
    let current = true;
    void backend.knownNames(chosen).catch(() => []).then((names) => {
      if (current) setKnown({ caseId: chosen, names });
    });
    return () => { current = false; };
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
    }, () => {});
    return () => { current = false; };
  }, [backend, caseId, ready, silence]);

  // While a transcript is read, its sound is decoded ahead and held; closing
  // the reading, whatever closes it, ends the process and forgets the sound.
  const reading = open && loaded && loaded.caseId === caseId && loaded.transcript.id === ready
    ? `${caseId}:${ready}` : null;
  useEffect(() => {
    if (!reading || !caseId) return;
    void backend.prepare(caseId).catch(() => {});
    return () => {
      silence();
      void backend.closeListening().catch(() => {});
    };
  }, [backend, caseId, reading, silence]);

  // Never what was loaded for another dossier, even for one render.
  const shown = loaded && loaded.caseId === caseId && loaded.transcript.id === ready ? loaded.transcript : null;
  const key = shown ? `${caseId}:${shown.id}` : "";
  const draft = shown ? drafts[key] ?? draftOf(shown) : null;

  // Stable, so that only the paragraph which changes is drawn again.
  const current = useRef({ key, shown, draft, caseId, t });
  current.current = { key, shown, draft, caseId, t };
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
      void backend.stopListening().catch(() => {});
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
    } catch {
      if (request.current !== mine) return;
      silence();
      setError(t.playFailed);
    }
  }, [backend, silence]);
  const onListen = useCallback((paragraph: number | null) => void listen(paragraph), [listen]);

  if (!status) return null;

  const act = (work: Promise<unknown>) => {
    setError(null);
    void work.then(refresh, () => setError(t.failed));
  };
  const running = status.running;
  const left = running ? minutesLeft(running) : null;
  const card = running || here?.kind === "ready" || here?.kind === "refused" || status.readyElsewhere.length > 0;

  return <>
    {card && !(shown && open) && <aside className="audio-card" aria-label={t.recording}>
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
        <p>{here.message}</p>
        <button type="button" className="button" onClick={() => act(backend.discard(caseId!))}>{t.close}</button>
      </section>}
      {status.readyElsewhere.map((name, index) => <section key={index}><p role="status">{t.readyElsewhere(name)}</p></section>)}
      {error && !open && <p className="feedback error" role="alert">{error}</p>}
      <label className="audio-language">{t.language}
        <select value={language} onChange={(event) => setLanguage(event.target.value as AudioLanguage)}>
          <option value="fr">Français</option><option value="en">English</option>
        </select>
      </label>
    </aside>}
    {chosen && known?.caseId === chosen && <AudioSetup key={chosen} t={t} known={known.names}
      onStart={(names) => act(backend.start(chosen, names))} onCancel={() => act(backend.discard(chosen))} />}
    {draft && open && <AudioReview key={key} t={t} draft={draft} change={edit} listening={listening} error={error}
      onListen={onListen} onLater={() => setOpen(false)}
      onDiscard={() => { silence(); act(backend.discard(caseId!)); }} />}
  </>;
}
