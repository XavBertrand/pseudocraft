import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Dialog } from "./Dialog";
import { canMerge, cutUp, namesake, quietVoice, twins, type Block, type Change, type Draft } from "./draft";
import { NameSpellings } from "./NameSpellings";
import { ParagraphEditor, type VoiceOption } from "./ParagraphEditor";
import { ParagraphRow } from "./ParagraphRow";
import { occurrences, renamed } from "./spelling";
import type { AudioText } from "./texts";
import { SamePerson } from "./VoiceName";

/** What the user may want to look at; nothing waits for it. */
const doubtful = (block: Block) => block.uncertain || (block.gap && !block.text.trim());

export function AudioReview({ t, draft, change, listening, accepting, error, editing: reopened, changed = false,
  onListen, onLater, onDiscard, onDiscardChanges, onAccept }: {
  t: AudioText;
  draft: Draft;
  change: (action: Change) => void;
  listening: { key: number; waiting: boolean } | null;
  accepting: boolean;
  error: string | null;
  /** Reopened from the names review: nothing to give up, and maybe no sound. */
  editing?: { recording: "present" | "missing" | "changed"; focus?: { paragraph: number; word: string } } | null;
  /** The reopened transcript differs from the one of the review. */
  changed?: boolean;
  onListen: (key: number | null) => void;
  onLater: () => void;
  onDiscard: () => void;
  /** Forget what changed since the review was made, and go back to it. */
  onDiscardChanges?: () => void;
  onAccept: (draft: Draft) => void;
}) {
  /** What is asked: to give the transcript up, to drop the changes, or what
   * to do with changes on leaving. */
  const [confirming, setConfirming] = useState<"all" | "changes" | "leaving" | null>(null);
  // The paragraph asked for, counted as the accepted text holds them.
  const [focus] = useState(() => {
    const asked = reopened?.focus;
    const written = draft.blocks.filter((block) => block.gap || block.text.trim());
    const block = asked && written[asked.paragraph];
    return block ? { key: block.key, word: asked.word } : null;
  });
  const [editing, setEditing] = useState<number | null>(focus?.key ?? null);
  const silent = reopened && reopened.recording !== "present" ? reopened.recording : null;
  const list = useRef<HTMLOListElement>(null);
  /** The text to give the keyboard back to once its editor is gone. */
  const back = useRef<number | null>(null);
  const visited = useRef(-1);

  /** A name the user wrote otherwise in one place, offered once for the others. */
  const [offer, setOffer] = useState<[string, string] | null>(null);
  const offered = useRef(new Set<string>());
  const asRead = useRef<{ key: number; text: string } | null>(null);
  useEffect(() => {
    const before = asRead.current;
    const now = draft.blocks.find((block) => block.key === editing);
    asRead.current = now ? { key: now.key, text: now.text } : null;
    if (!before) return;
    const after = draft.blocks.find((block) => block.key === before.key);
    if (after) propose(before.text, after.text);
    // Only when a correction is closed, never while it is typed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editing]);
  /** Offers, once, to write the same correction wherever else the fault is. */
  function propose(before: string, after: string) {
    const pair = renamed(before, after, Boolean(reopened));
    if (!pair || offered.current.has(pair.join("\n"))) return false;
    if (!draft.blocks.some((block) => occurrences(block.text, pair[0]))) return false;
    offered.current.add(pair.join("\n"));
    setOffer(pair);
    return true;
  }

  function apply() {
    setConfirming(null);
    const open = draft.blocks.find((block) => block.key === editing);
    setEditing(null);
    // A correction still open may be wanted elsewhere: that is asked first.
    if (open && asRead.current?.key === open.key && propose(asRead.current.text, open.text)) return;
    onAccept(draft);
  }
  /** Leaving the screen: a change is applied or dropped, never left waiting. */
  function leave() {
    setEditing(null);
    if (!reopened || !changed) onLater();
    else if (!accepting) setConfirming("leaving");
  }
  const left = offer ? draft.blocks.reduce((sum, block) => sum + occurrences(block.text, offer[0]), 0) : 0;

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
  // Read when a name is opened, so that typing one does not redraw every row.
  const latest = useRef({ draft, label });
  latest.current = { draft, label };
  const others = useCallback(() => latest.current.draft.voices.map((voice) => ({ voice, label: latest.current.label(voice) })), []);
  const join = useCallback((voice: number, as: number) => change({ type: "same", voice, as }), [change]);
  const named = useCallback((voice: number) => {
    const as = namesake(latest.current.draft, voice);
    if (as !== null) join(voice, as);
  }, [join]);
  const pair = twins(draft);
  /** A transcript read back may hold one voice in several paragraphs. */
  const [wasCutUp] = useState(() => Boolean(reopened) && cutUp(draft));
  /** The voices the user said are other people. */
  const [apart, setApart] = useState<number[]>([]);
  const quiet = quietVoice(draft, apart);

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

  return <Dialog title={t.title} className={silent ? "audio-review audio-mute" : "audio-review"}
    cross={reopened ? { label: t.cross, leave } : undefined}
    onClose={() => editing === null ? leave() : setEditing(null)}>
    <div inert={accepting}>
    <p className="audio-hint">{t.clickToCorrect}</p>
    {silent && <p className="feedback error" role="status">{t.silent[silent]}</p>}
    {doubts.length > 0 && <div className="audio-doubts">
      <span>{t.toCheck(doubts.length)}</span>
      <button type="button" className="button" onClick={(event) => { event.stopPropagation(); next(); }}>{t.next}</button>
    </div>}
    {draft.joined && <div className="audio-doubts" role="status">
      <span>{t.joined(...draft.joined)}</span>
      <button type="button" className="text-button" onClick={() => change({ type: "undo" })}>{t.undoJoin}</button>
    </div>}
    {pair && <div className="audio-doubts">
      <span>{t.twins(...pair)}</span>
      <button type="button" className="button" onClick={() => join(pair[1], pair[0])}>{t.bringTogether}</button>
    </div>}
    {wasCutUp && cutUp(draft) && <div className="audio-doubts">
      <span>{t.cutUp}</span>
      <button type="button" className="button" onClick={() => change({ type: "regroup" })}>{t.bringTogether}</button>
    </div>}
    {quiet !== null && <div className="audio-doubts audio-quiet">
      <span>{t.quiet(label(quiet.voice))}</span>
      <button type="button" className="button" onClick={(event) => {
        event.stopPropagation();
        textOf(quiet.key)?.scrollIntoView?.({ block: "center" });
        onListen(quiet.key);
      }}>{t.hear}</button>
      <SamePerson t={t} voice={quiet.voice} others={others()} onSame={join} />
      <button type="button" className="text-button" onClick={() => setApart([...apart, quiet.voice])}>{t.someoneElse}</button>
    </div>}
    <NameSpellings t={t} blocks={draft.blocks} change={change} onShow={(key) => {
      textOf(key)?.scrollIntoView?.({ block: "center" });
      onListen(key);
    }} />
    {offer && left > 0 && <div className="audio-doubts">
      <span>{t.everywhere(offer[0], offer[1])}</span>
      <button type="button" className="button" onClick={() => {
        change({ type: "everywhere", from: offer[0], to: offer[1] });
        setOffer(null);
      }}>{t.writeEverywhere(left)}</button>
      <button type="button" className="text-button" onClick={() => setOffer(null)}>{t.ignore}</button>
    </div>}
    <ol ref={list} className="audio-paragraphs">
      {draft.blocks.map((block, index) => {
        const heard = listening?.key === block.key ? listening.waiting ? "waiting" : "playing" : null;
        const before = draft.blocks[index - 1];
        if (editing === block.key) {
          return <ParagraphEditor key={`edit ${block.key}`} t={t} block={block} voices={options}
            previous={canMerge(before, block) ? before.key : null} listening={heard} change={change}
            select={focus?.key === block.key ? focus.word : undefined}
            onListen={onListen} onClose={(to, focus) => {
              back.current = focus ? block.key : null;
              // Unless another paragraph was opened meanwhile.
              setEditing((now) => now === block.key ? to : now);
            }} />;
        }
        return <ParagraphRow key={block.key} t={t} block={block}
          turn={before && before.voice === block.voice ? null : label(block.voice)}
          listening={heard} onOpen={open} onListen={onListen} onRename={rename}
          others={others} onNamed={named} onSame={join} />;
      })}
    </ol>
    </div>
    <div className="audio-footer">
      {error && <p className="feedback error" role="alert">{error}</p>}
      {reopened && accepting && <p className="audio-hint" role="status">{t.updating}</p>}
      <div className="audio-actions">
        {draft.past.length > 0 && <button type="button" className="button audio-undo" disabled={accepting}
          onClick={() => change({ type: "undo" })}>{t.undo}</button>}
        {!reopened && <>
          <button type="button" className="button" onClick={() => setConfirming("all")}>{t.discard}</button>
          <button type="button" className="button" onClick={onLater}>{t.later}</button>
          <button type="button" className="button primary" disabled={accepting}
            onClick={() => onAccept(draft)}>{t.accept}</button>
        </>}
        {reopened && !changed && <button type="button" className="button primary" onClick={onLater}>{t.back}</button>}
        {reopened && changed && <>
          <button type="button" className="button" disabled={accepting}
            onClick={() => setConfirming("changes")}>{t.discardChanges}</button>
          <button type="button" className="button primary" disabled={accepting} onClick={apply}>{t.applyChanges}</button>
        </>}
      </div>
    </div>
    {confirming === "all" && <Question title={t.discardTitle} note={t.discardNote} onClose={() => setConfirming(null)}
      answers={[[t.keep, () => setConfirming(null)], [t.discard, onDiscard, "danger"]]} />}
    {confirming === "changes" && <Question title={t.discardChangesTitle} note={t.discardChangesNote}
      onClose={() => setConfirming(null)}
      answers={[[t.goOn, () => setConfirming(null)], [t.discardChanges, () => onDiscardChanges?.(), "danger"]]} />}
    {confirming === "leaving" && <Question title={t.pendingTitle} onClose={() => setConfirming(null)}
      answers={[[t.goOn, () => setConfirming(null)], [t.dontApply, () => onDiscardChanges?.()], [t.apply, apply, "primary"]]} />}
  </Dialog>;
}

/** A question over the reading. The first answer, the safe one, has the
 * keyboard; it goes back where it was once the question is gone. */
function Question({ title, note, answers, onClose }: {
  title: string;
  note?: string;
  answers: [label: string, chosen: () => void, look?: "primary" | "danger"][];
  onClose: () => void;
}) {
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    first.current?.focus();
    return () => { if (before?.isConnected) before.focus(); };
  }, []);
  return <Dialog title={title} onClose={onClose}>
    {note && <p>{note}</p>}
    <div className="audio-actions">
      {answers.map(([label, chosen, look], index) => <button key={label} ref={index ? undefined : first} type="button"
        className={look ? `button ${look}` : "button"} onClick={(event) => { event.stopPropagation(); chosen(); }}>{label}</button>)}
    </div>
  </Dialog>;
}
