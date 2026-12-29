import { useEffect, useMemo, useState } from "react";
import { Dialog } from "./Dialog";
import { canMerge, type Change, type Draft } from "./draft";
import { ParagraphRow, type VoiceOption } from "./ParagraphRow";
import type { AudioText } from "./texts";

export function AudioReview({ t, draft, change, listening, error, onListen, onLater, onDiscard, onAccept }: {
  t: AudioText;
  draft: Draft;
  change: (action: Change) => void;
  listening: { key: number; waiting: boolean } | null;
  error: string | null;
  onListen: (key: number | null) => void;
  onLater: () => void;
  onDiscard: () => void;
  /** Absent while the names review of a transcript does not exist. */
  onAccept?: (draft: Draft) => void;
}) {
  const [confirming, setConfirming] = useState(false);
  const options = useMemo((): VoiceOption[] => [
    ...draft.voices.map((voice) => ({ value: String(voice), label: draft.names[voice]?.trim() || t.speaker(voice) })),
    { value: "", label: t.unknown },
    { value: "new", label: t.newVoice },
  ], [draft.voices, draft.names, t]);

  return <Dialog title={t.title} className="audio-review" onClose={onLater}>
    <p className="audio-hint">{t.intro}</p>
    {draft.voices.length > 0 && <fieldset className="audio-voices">
      <legend>{t.voices}</legend>
      {draft.voices.map((voice) => <label key={voice}>{t.speaker(voice)}
        <input type="text" value={draft.names[voice] ?? ""} autoComplete="off" spellCheck={false}
          aria-label={t.voiceName(voice)} placeholder={t.speaker(voice)}
          onChange={(event) => change({ type: "name", voice, name: event.target.value, at: Date.now() })} />
      </label>)}
    </fieldset>}
    <ol className="audio-paragraphs">
      {draft.blocks.map((block, index) => <ParagraphRow key={block.key} t={t} block={block} voices={options}
        joinable={canMerge(draft.blocks[index - 1], block)}
        listening={listening?.key === block.key ? listening.waiting ? "waiting" : "playing" : null}
        change={change} onListen={onListen} />)}
    </ol>
    <div className="audio-footer">
      {error && <p className="feedback error" role="alert">{error}</p>}
      {!onAccept && <p className="audio-hint" id="audio-accept-note">{t.acceptLater}</p>}
      <div className="audio-actions">
        <button type="button" className="button audio-undo" disabled={!draft.past.length}
          onClick={() => change({ type: "undo" })}>{t.undo}</button>
        <button type="button" className="button" onClick={() => setConfirming(true)}>{t.discard}</button>
        <button type="button" className="button" onClick={onLater}>{t.later}</button>
        <button type="button" className="button primary" disabled={!onAccept}
          aria-describedby={onAccept ? undefined : "audio-accept-note"}
          onClick={() => onAccept?.(draft)}>{t.accept}</button>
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
