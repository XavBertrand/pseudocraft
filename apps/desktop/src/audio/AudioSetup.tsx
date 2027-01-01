import { useEffect, useRef, useState } from "react";
import { Dialog } from "./Dialog";
import type { AudioText } from "./texts";

/** Asked before transcribing: the names help the transcription only if known by then. */
export function AudioSetup({ t, known, error, onStart, onCancel }: {
  t: AudioText;
  /** `null` while the names of the dossier are being read. */
  known: string[] | null;
  error: string | null;
  onStart: (names: string[]) => void;
  onCancel: () => void;
}) {
  // What the user typed wins over the names arriving afterwards.
  const [typed, setTyped] = useState<string | null>(null);
  const names = typed ?? known?.join("\n") ?? "";
  // The names are optional: once they are there, Enter is enough to go on.
  const start = useRef<HTMLButtonElement>(null);
  const untouched = useRef(true);
  untouched.current = typed === null;
  const ready = known !== null;
  useEffect(() => {
    if (ready && untouched.current) start.current?.focus();
  }, [ready]);
  return <Dialog title={t.recording} className="audio-setup" onClose={onCancel}>
    <form onSubmit={(event) => {
      event.preventDefault();
      onStart(names.split("\n").map((name) => name.trim()).filter(Boolean));
    }}>
      <label htmlFor="audio-names">{t.namesLabel}</label>
      <textarea id="audio-names" rows={6} value={names} autoComplete="off" spellCheck={false}
        aria-describedby="audio-names-hint" onChange={(event) => setTyped(event.target.value)} />
      <p id="audio-names-hint" className="audio-hint">{t.namesHint}</p>
      {!known && <p className="audio-hint" role="status">{t.namesLoading}</p>}
      {error && <p className="feedback error" role="alert">{error}</p>}
      <div className="audio-actions">
        <button type="button" className="button" onClick={onCancel}>{t.cancel}</button>
        <button ref={start} type="submit" className="button primary" disabled={!known}>{t.transcribe}</button>
      </div>
    </form>
  </Dialog>;
}
