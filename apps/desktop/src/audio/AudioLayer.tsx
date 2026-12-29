import { useCallback, useEffect, useRef, useState } from "react";
import { AudioReview } from "./AudioReview";
import { AudioSetup } from "./AudioSetup";
import { nativeAudio } from "./backend";
import { audioTexts, type AudioLanguage } from "./texts";
import { minutesLeft } from "./time";
import type { AudioBackend, AudioStatus, Edits, Transcript } from "./types";
import "./audio.css";

const NO_EDITS: Edits = { texts: {}, voices: {} };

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
  const [edits, setEdits] = useState<Record<string, Edits>>({});
  const [playing, setPlaying] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const sound = useRef<{ context: AudioContext; source: AudioBufferSourceNode } | null>(null);
  const request = useRef(0);
  const t = audioTexts[language];

  const stop = useCallback(() => {
    request.current++;
    if (sound.current) {
      sound.current.source.onended = null;
      sound.current.source.stop();
      void sound.current.context.close();
      sound.current = null;
    }
    setPlaying(null);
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

  useEffect(() => stop, [stop]);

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
    stop();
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
  }, [backend, caseId, ready, stop]);

  if (!status) return null;

  const act = (work: Promise<unknown>) => {
    setError(null);
    void work.then(refresh, () => setError(t.failed));
  };
  // Never what was loaded for another dossier, even for one render.
  const shown = loaded && loaded.caseId === caseId && loaded.transcript.id === ready ? loaded.transcript : null;
  const key = shown ? `${caseId}:${shown.id}` : "";

  async function listen(index: number | null) {
    stop();
    setError(null);
    if (index === null || !shown || !caseId) return;
    const paragraph = shown.paragraphs[index];
    const mine = ++request.current;
    setPlaying(index);
    try {
      const bytes = await backend.play(caseId, paragraph.startMs, paragraph.endMs);
      if (request.current !== mine) return;
      const samples = new Int16Array(bytes);
      const context = new AudioContext();
      const buffer = context.createBuffer(1, Math.max(1, samples.length), 16_000);
      buffer.getChannelData(0).set(Float32Array.from(samples, (sample) => sample / 32_768));
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      source.onended = () => stop();
      sound.current = { context, source };
      source.start();
    } catch {
      if (request.current !== mine) return;
      setPlaying(null);
      setError(t.playFailed);
    }
  }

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
    {shown && open && <AudioReview key={key} t={t} transcript={shown} edits={edits[key] ?? NO_EDITS}
      playing={playing} error={error}
      onEdit={(next) => setEdits((all) => ({ ...all, [key]: next }))}
      onListen={(index) => void listen(index)}
      onLater={() => { stop(); setOpen(false); }}
      onDiscard={() => { stop(); act(backend.discard(caseId!)); }} />}
  </>;
}
