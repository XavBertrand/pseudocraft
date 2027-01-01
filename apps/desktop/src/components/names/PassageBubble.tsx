import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import type { TextesRevue } from "../../lib/textesRevue";
import { byteAt, positions } from "../../review/positions";
import type { Word } from "../../review/model";
import type { AliasKind } from "../../review/categories";
import type { WordKind } from "../../types/workspace";
import { HideAs } from "./WordMenu";

type Span = { start: number; end: number };
/** What the native side would mask, the passage holding the chosen words first. */
interface Found { wanted: string; spans: { span: Span; written: string }[] }

const oneLine = (value: string) => value.replace(/\s+/gu, " ").trim();

/** The first writing of these words which the review does not already hide whole. */
function search(text: string, words: Word[], typed: string): { from: number; to: number } | "missing" | "covered" {
  const pattern = typed.trim().split(/\s+/u).map(part => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("\\s+");
  if (!pattern) return "missing";
  const hidden = words.flatMap(word => word.occurrences.filter(at => at.state === "hidden"));
  let written = false;
  for (const match of text.matchAll(new RegExp(pattern, "gu"))) {
    written = true;
    const from = match.index, to = from + match[0].length;
    if (!hidden.some(at => at.from <= from && to <= at.to)) return { from, to };
  }
  return written ? "covered" : "missing";
}

/**
 * Hides a passage the user chose: selected with the mouse, or typed, which
 * needs no mouse. Nothing changes before the second, explicit action.
 */
export function PassageBubble({ text, words, selected, anchor, texts, busy, suggestedAt, onPreview, onHide, onClose }: {
  text: string;
  words: Word[];
  /** String indices of a mouse selection; absent to type the words. */
  selected?: { from: number; to: number };
  anchor?: DOMRect;
  texts: TextesRevue;
  busy: boolean;
  suggestedAt(span: Span): AliasKind | undefined;
  onPreview(start: number, end: number): Promise<Span[]>;
  onHide(span: Span, written: string, category?: WordKind): void;
  onClose(): void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [typed, setTyped] = useState("");
  const [more, setMore] = useState(false);
  const [found, setFound] = useState<Found | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [looking, setLooking] = useState(false);
  const asked = useRef(0);
  const labels = texts.passage;

  async function look(from: number, to: number) {
    // Surrounding spaces belong to the gesture, not to the passage.
    const value = text.slice(from, to);
    from += value.length - value.trimStart().length;
    to -= value.length - value.trimEnd().length;
    const request = ++asked.current;
    setFound(null);
    setProblem(null);
    if (from >= to) return setProblem(labels.refused);
    setLooking(true);
    const offsets = positions(text);
    const start = byteAt(offsets, from), end = byteAt(offsets, to);
    try {
      const spans = await onPreview(start, end);
      if (request !== asked.current) return;
      const unit = (byte: number) => offsets.units[byte]!;
      const listed = spans.map(span => ({ span, written: text.slice(unit(span.start), unit(span.end)) }));
      listed.sort((a, b) => Number(b.span.start < end && start < b.span.end) - Number(a.span.start < end && start < a.span.end));
      if (listed.length) setFound({ wanted: text.slice(from, to), spans: listed });
      else setProblem(labels.refused);
    } catch (error) {
      if (request === asked.current) setProblem(error === "selection_across_passages" ? labels.across : labels.refused);
    } finally {
      if (request === asked.current) setLooking(false);
    }
  }
  useEffect(() => {
    if (selected) void look(selected.from, selected.to);
    else box.current?.querySelector("input")?.focus();
    return () => { asked.current++; };
  }, [selected?.from, selected?.to]);
  useEffect(() => {
    if (found) box.current?.querySelector<HTMLElement>("button.primary, .names-hide-as button")?.focus({ preventScroll: true });
  }, [found]);
  useLayoutEffect(() => {
    const element = box.current!;
    const height = element.offsetHeight, width = element.offsetWidth;
    const left = anchor ? anchor.left : (window.innerWidth - width) / 2;
    const top = !anchor ? 120 : anchor.bottom + height + 12 < window.innerHeight ? anchor.bottom + 8 : anchor.top - height - 8;
    element.style.left = `${Math.max(12, Math.min(left, window.innerWidth - width - 12))}px`;
    element.style.top = `${Math.max(12, Math.min(top, window.innerHeight - height - 12))}px`;
  });

  function submit(event: FormEvent) {
    event.preventDefault();
    const at = search(text, words, typed);
    if (typeof at === "string") {
      asked.current++;
      setFound(null);
      setLooking(false);
      setProblem(labels[at]);
    } else void look(at.from, at.to);
  }

  const first = found && oneLine(found.spans[0]!.written);
  const others = found ? [...new Set(found.spans.map(entry => oneLine(entry.written)))].filter(value => value !== first) : [];
  const suggested = found ? suggestedAt(found.spans[0]!.span) : undefined;
  return <div ref={box} className="names-bubble" role="dialog" aria-label={labels.title}
    onKeyDown={event => { if (event.key === "Escape") { event.stopPropagation(); onClose(); } }}>
    {!selected && <form onSubmit={submit}>
      <label>{labels.label}
        <input type="text" autoComplete="off" spellCheck={false} value={typed}
          onChange={event => { setTyped(event.target.value); setFound(null); setProblem(null); asked.current++; setLooking(false); }} />
      </label>
      <button type="submit" className="button" disabled={!typed.trim() || looking}>{labels.find}</button>
    </form>}
    {looking && <p role="status">{labels.looking}</p>}
    {problem && <p className="names-note" role="alert">{problem}</p>}
    {found && <>
      <p><strong>{labels.ask(first!)}</strong></p>
      {first !== oneLine(found.wanted) && <p className="names-note">{labels.grown}</p>}
      {others.map(value => <p key={value} className="names-note">{labels.also(value)}</p>)}
      <p className="names-note">{labels.places(found.spans.length)} {labels.exact}</p>
    </>}
    {found && !suggested && <HideAs texts={texts} busy={busy} more={more} onMore={() => setMore(true)}
      onHide={category => onHide(found.spans[0]!.span, first!, category)} />}
    <div className="names-steps">
      {found && suggested ? <button type="button" className="button primary" aria-disabled={busy}
        onClick={() => { if (!busy) onHide(found.spans[0]!.span, first!, suggested); }}>{labels.title}</button> : <span />}
      <button type="button" className="text-button" onClick={onClose}>{labels.cancel}</button>
    </div>
  </div>;
}
