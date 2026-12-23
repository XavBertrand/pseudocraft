import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { TextesRevue } from "../../lib/textesRevue";
import type { Gesture, Word } from "../../review/model";
import { Corrections, corrections } from "./WordChoices";

/** What can be done with a word, next to it. */
export function WordBubble({ word, occurrence, replacement, anchor, texts, busy, locked, onGesture, onStep, onClose }: {
  word: Word;
  /** Index of the occurrence the bubble points at. */
  occurrence: number;
  replacement?: string;
  anchor(): HTMLElement | null;
  texts: TextesRevue;
  busy: boolean;
  locked: boolean;
  onGesture(gesture: Gesture): void;
  onStep(by: 1 | -1): void;
  onClose(restoreFocus: boolean): void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [correcting, setCorrecting] = useState(false);
  const count = word.occurrences.length;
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

  const act = (kind: "hide" | "keep" | "reopen", label: string, main = false) => !locked && word.actions[kind]
    && <button type="button" className={main ? "button primary" : "button"} aria-disabled={busy}
      onClick={() => onGesture({ kind })}>{label}</button>;
  const choices = (className: string) => <Corrections word={word} texts={texts} className={className} busy={busy}
    onGesture={onGesture} />;
  const offered = !locked && (word.actions.hide || word.actions.keep || word.actions.reopen || corrections(word));

  return <div ref={box} className="names-bubble" role="dialog" aria-label={texts.bubble}
    onKeyDown={event => { if (event.key === "Escape") { event.stopPropagation(); onClose(true); } }}>
    {word.state === "question" ? <p><strong>{texts.question(word.text, word.category ?? "autre")}</strong></p>
      : state === "hidden" ? <p className={`names-arrow of-${word.category ?? "autre"}`}>{word.text} → <strong>{replacement ?? "…"}</strong></p>
      : <p><strong>{word.text}</strong> {texts.staysVisible} {!locked && word.state === "oubli" && corrections(word) && texts.hideIt}</p>}
    {word.attachedTo !== undefined && <p className="names-note">{texts.attachedTo(word.attachedTo)}</p>}
    {word.near !== undefined && <p className="names-note">{texts.alike(word.near)}</p>}
    {word.state === "question" ? <>
      {act("hide", texts.hide, true)}
      {act("keep", texts.keep)}
    </> : <>
      {act("hide", count > 1 ? texts.hideEverywhere : texts.hide, true)}
      {word.state === "hidden" && act("keep", count > 1 ? texts.keepEverywhere : texts.keepVisible)}
      {act("reopen", texts.reopen)}
    </>}
    {!locked && corrections(word) && (word.state === "oubli" ? choices("button") : <div className="names-nature">
      {word.state !== "question" && word.category && <span>{texts.recognized(texts.kinds[word.category])}</span>}
      <button type="button" className="text-button" aria-expanded={correcting} onClick={() => setCorrecting(!correcting)}>
        {word.state === "question" ? texts.other
          : word.actions.recategorize.length ? texts.notA(word.category ?? "autre") : texts.correct}</button>
      {correcting && <div className="names-sorts">{choices("button")}</div>}
    </div>)}
    {!offered && !locked && <p className="names-note">{texts.noChoice}</p>}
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
