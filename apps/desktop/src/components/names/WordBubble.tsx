import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { TextesRevue } from "../../lib/textesRevue";
import type { Gesture, Word } from "../../review/model";
import { WordMenu, WordNotes } from "./WordMenu";

/** What can be done with a word, next to it. */
export function WordBubble({ word, occurrence, replacement, anchor, texts, busy, locked, canLeave, onGesture, onStep, onClose, spell }: {
  word: Word;
  /** Index of the occurrence the bubble points at. */
  occurrence: number;
  replacement?: string;
  anchor(): HTMLElement | null;
  texts: TextesRevue;
  busy: boolean;
  locked: boolean;
  canLeave: boolean;
  onGesture(gesture: Gesture): void;
  onStep(by: 1 | -1): void;
  onClose(restoreFocus: boolean): void;
  /** Only for a transcript: opens it on this word. */
  spell?: { label: string; open(): void };
}) {
  const box = useRef<HTMLDivElement>(null);
  const count = word.occurrences.length;
  // Held here so that a longer list moves the bubble back onto the screen.
  const [more, setMore] = useState(false);
  const state = word.occurrences[occurrence]?.state ?? word.state;

  function place() {
    const element = box.current, near = anchor();
    if (!element || !near) return;
    const at = near.getBoundingClientRect(), height = element.offsetHeight, width = element.offsetWidth;
    element.style.left = `${Math.max(12, Math.min(at.left, window.innerWidth - width - 12))}px`;
    const top = at.bottom + height + 12 < window.innerHeight ? at.bottom + 8 : at.top - height - 8;
    // The word may be scrolled out of the frame: the bubble stays on screen.
    element.style.top = `${Math.max(12, Math.min(top, window.innerHeight - height - 12))}px`;
  }
  useLayoutEffect(place);
  useEffect(() => {
    const outside = (event: Event) => {
      const target = event.target as HTMLElement;
      if (!box.current?.contains(target) && !target.closest?.("[data-from], [data-opens]")) onClose(false);
    };
    window.addEventListener("scroll", place, true);
    window.addEventListener("resize", place);
    document.addEventListener("mousedown", outside);
    return () => {
      window.removeEventListener("scroll", place, true);
      window.removeEventListener("resize", place);
      document.removeEventListener("mousedown", outside);
    };
  });
  useEffect(() => {
    box.current?.querySelector<HTMLElement>("button, select")?.focus({ preventScroll: true });
  }, []);

  return <div ref={box} className="names-bubble" role="dialog" aria-label={texts.bubble}
    onKeyDown={event => { if (event.key === "Escape") { event.stopPropagation(); onClose(true); } }}>
    {word.state === "question" ? <p><strong>{word.plural ? texts.alsoHide(word.text) : texts.question(word.text, word.category ?? "autre")}</strong></p>
      : state === "hidden" ? <p className={`names-arrow of-${word.category ?? "autre"}`}>{word.text} → <strong>{replacement ?? "…"}</strong></p>
      : <p><strong>{word.text}</strong> {texts.staysVisible}</p>}
    <WordNotes word={word} texts={texts} replacement={replacement} />
    {!locked && <WordMenu word={word} texts={texts} busy={busy} canLeave={canLeave} onGesture={onGesture}
      more={more} onMore={() => setMore(true)} />}
    {!locked && spell && <button type="button" className="text-button" aria-disabled={busy}
      onClick={() => { if (!busy) spell.open(); }}>{spell.label}</button>}
    <div className="names-steps">
      {count > 1 ? <>
        <button type="button" className="text-button" onClick={() => onStep(-1)}>{texts.previous}</button>
        <span role="status">{texts.position(occurrence + 1, count)}</span>
        <button type="button" className="text-button" onClick={() => onStep(1)}>{texts.next}</button>
      </> : <span />}
      <button type="button" className="text-button" onClick={() => onClose(true)}>{texts.close}</button>
    </div>
  </div>;
}
