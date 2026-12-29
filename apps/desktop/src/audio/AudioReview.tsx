import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Dialog } from "./Dialog";
import { canMerge, type Block, type Change, type Draft } from "./draft";
import { ParagraphEditor, type VoiceOption } from "./ParagraphEditor";
import { ParagraphRow } from "./ParagraphRow";
import type { AudioText } from "./texts";

/** What the user may want to look at; nothing waits for it. */
const doubtful = (block: Block) => block.uncertain || (block.gap && !block.text.trim());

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
  const [editing, setEditing] = useState<number | null>(null);
  const list = useRef<HTMLOListElement>(null);
  /** The text to give the keyboard back to once its editor is gone. */
  const back = useRef<number | null>(null);
  const visited = useRef(-1);

  const textOf = (key: number) => list.current?.querySelector<HTMLButtonElement>(`.audio-text[data-key="${key}"]`);
  useEffect(() => {
    if (back.current !== null) textOf(back.current)?.focus();
    back.current = null;
  }, [editing]);

  const label = useCallback((voice: number | null) =>
    voice === null ? t.unknown : draft.names[voice]?.trim() || t.speaker(voice), [draft.names, t]);
  const options = useMemo((): VoiceOption[] => [
    ...draft.voices.map((voice) => ({ value: String(voice), label: label(voice) })),
    { value: "", label: t.unknown },
    { value: "new", label: t.newVoice },
  ], [draft.voices, label, t]);
  const rename = useCallback((voice: number, name: string) =>
    change({ type: "name", voice, name, at: Date.now() }), [change]);
  const open = useCallback((key: number) => setEditing(key), []);

  const doubts = draft.blocks.flatMap((block, index) => doubtful(block) ? [index] : []);
  function next() {
    const index = doubts.find((index) => index > visited.current) ?? doubts[0];
    visited.current = index;
    setEditing(null);
    const key = draft.blocks[index].key;
    const text = textOf(key);
    if (text) {
      text.scrollIntoView?.({ block: "center" });
      text.focus();
    } else {
      // It was the one being corrected: its text comes back first.
      back.current = key;
    }
  }

  return <Dialog title={t.title} className="audio-review" onClose={() => editing === null ? onLater() : setEditing(null)}>
    <p className="audio-hint">{t.clickToCorrect}</p>
    {doubts.length > 0 && <div className="audio-doubts">
      <span>{t.toCheck(doubts.length)}</span>
      <button type="button" className="button" onClick={(event) => { event.stopPropagation(); next(); }}>{t.next}</button>
    </div>}
    <ol ref={list} className="audio-paragraphs">
      {draft.blocks.map((block, index) => {
        const heard = listening?.key === block.key ? listening.waiting ? "waiting" : "playing" : null;
        const before = draft.blocks[index - 1];
        if (editing === block.key) {
          return <ParagraphEditor key={`edit ${block.key}`} t={t} block={block} voices={options}
            previous={canMerge(before, block) ? before.key : null} listening={heard} change={change}
            onListen={onListen} onClose={(to, focus) => {
              back.current = focus ? block.key : null;
              // Unless another paragraph was opened meanwhile.
              setEditing((now) => now === block.key ? to : now);
            }} />;
        }
        return <ParagraphRow key={block.key} t={t} block={block}
          turn={before && before.voice === block.voice ? null : label(block.voice)}
          listening={heard} onOpen={open} onListen={onListen} onRename={rename} />;
      })}
    </ol>
    <div className="audio-footer">
      {error && <p className="feedback error" role="alert">{error}</p>}
      {!onAccept && <p className="audio-hint" id="audio-accept-note">{t.acceptLater}</p>}
      <div className="audio-actions">
        {draft.past.length > 0 && <button type="button" className="button audio-undo"
          onClick={() => change({ type: "undo" })}>{t.undo}</button>}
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
