import { Play, Square } from "lucide-react";
import { useEffect, useState } from "react";
import { Dialog } from "./Dialog";
import type { AudioText } from "./texts";
import { clock } from "./time";
import type { Edits, Paragraph, Transcript } from "./types";

export function AudioReview({ t, transcript, edits, playing, error, onEdit, onListen, onLater, onDiscard, onAccept }: {
  t: AudioText;
  transcript: Transcript;
  edits: Edits;
  /** Index of the paragraph being played. */
  playing: number | null;
  error: string | null;
  onEdit: (edits: Edits) => void;
  onListen: (index: number | null) => void;
  onLater: () => void;
  onDiscard: () => void;
  /** Absent while the names review of a transcript does not exist. */
  onAccept?: (edits: Edits) => void;
}) {
  const [confirming, setConfirming] = useState(false);
  const voices = [...new Set(transcript.paragraphs.flatMap(({ voice }) => voice === null ? [] : [voice]))].sort();
  const name = (paragraph: Paragraph) => paragraph.voice === null ? t.unknown
    : edits.voices[paragraph.voice]?.trim() || t.speaker(paragraph.voice);

  return <Dialog title={t.title} className="audio-review" onClose={onLater}>
    <p className="audio-hint">{t.intro}</p>
    {voices.length > 0 && <fieldset className="audio-voices">
      <legend>{t.voices}</legend>
      {voices.map((voice) => <label key={voice}>{t.speaker(voice)}
        <input type="text" value={edits.voices[voice] ?? ""} autoComplete="off" spellCheck={false}
          aria-label={t.voiceName(voice)} placeholder={t.speaker(voice)}
          onChange={(event) => onEdit({ ...edits, voices: { ...edits.voices, [voice]: event.target.value } })} />
      </label>)}
    </fieldset>}
    <ol className="audio-paragraphs">
      {transcript.paragraphs.map((paragraph, index) => {
        const time = clock(paragraph.startMs);
        const text = edits.texts[index] ?? paragraph.text;
        return <li key={index} className={paragraph.text === null ? "audio-missing" : undefined}>
          <div className="audio-turn">
            <button type="button" className="button audio-listen" aria-pressed={playing === index}
              aria-label={playing === index ? t.stop : t.listen(time)}
              onClick={() => onListen(playing === index ? null : index)}>
              {playing === index ? <Square size={14} aria-hidden="true" /> : <Play size={14} aria-hidden="true" />}
            </button>
            <time>{time}</time>
            <strong>{name(paragraph)}</strong>
            {paragraph.uncertain && <span className="audio-uncertain">{t.uncertain}</span>}
          </div>
          {text === null
            ? <p><mark>{t.missing}</mark> {t.missingNote}</p>
            : <textarea value={text} rows={Math.max(1, Math.ceil(text.length / 80))} aria-label={t.text(time)}
              spellCheck lang="fr"
              onChange={(event) => onEdit({ ...edits, texts: { ...edits.texts, [index]: event.target.value } })} />}
        </li>;
      })}
    </ol>
    <div className="audio-footer">
      {error && <p className="feedback error" role="alert">{error}</p>}
      {!onAccept && <p className="audio-hint" id="audio-accept-note">{t.acceptLater}</p>}
      <div className="audio-actions">
        <button type="button" className="button" onClick={() => setConfirming(true)}>{t.discard}</button>
        <button type="button" className="button" onClick={onLater}>{t.later}</button>
        <button type="button" className="button primary" disabled={!onAccept}
          aria-describedby={onAccept ? undefined : "audio-accept-note"}
          onClick={() => onAccept?.(edits)}>{t.accept}</button>
      </div>
    </div>
    {confirming && <ConfirmDiscard t={t} onKeep={() => setConfirming(false)} onDiscard={onDiscard} />}
  </Dialog>;
}

function ConfirmDiscard({ t, onKeep, onDiscard }: { t: AudioText; onKeep: () => void; onDiscard: () => void }) {
  useEffect(() => { document.getElementById("audio-keep")?.focus(); }, []);
  return <Dialog title={t.discardTitle} onClose={onKeep}>
    <p>{t.discardNote}</p>
    <div className="audio-actions">
      <button id="audio-keep" type="button" className="button" onClick={onKeep}>{t.keep}</button>
      <button type="button" className="button danger" onClick={onDiscard}>{t.discard}</button>
    </div>
  </Dialog>;
}
