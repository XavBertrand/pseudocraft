import { useState } from "react";
import { Dialog } from "./Dialog";
import type { AudioText } from "./texts";

/** Asked before transcribing: the names help the transcription only if known by then. */
export function AudioSetup({ t, known, onStart, onCancel }: {
  t: AudioText;
  known: string[];
  onStart: (names: string[]) => void;
  onCancel: () => void;
}) {
  const [names, setNames] = useState(known.join("\n"));
  return <Dialog title={t.recording} className="audio-setup" onClose={onCancel}>
    <form onSubmit={(event) => {
      event.preventDefault();
      onStart(names.split("\n").map((name) => name.trim()).filter(Boolean));
    }}>
      <label htmlFor="audio-names">{t.namesLabel}</label>
      <textarea id="audio-names" rows={6} value={names} autoComplete="off" spellCheck={false}
        aria-describedby="audio-names-hint" onChange={(event) => setNames(event.target.value)} />
      <p id="audio-names-hint" className="audio-hint">{t.namesHint}</p>
      <div className="audio-actions">
        <button type="button" className="button" onClick={onCancel}>{t.cancel}</button>
        <button type="submit" className="button primary">{t.transcribe}</button>
      </div>
    </form>
  </Dialog>;
}
