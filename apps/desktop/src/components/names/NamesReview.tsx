import "./names-review.css";
import { EDIT_TRANSCRIPT, type EditTranscript } from "../../audio/events";
import { useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import { messageFor } from "../../lib/backend";
import type { Language } from "../../lib/textes";
import { textesRevue, textesEnregistrement } from "../../lib/textesRevue";
import type { Gesture, Word, WordCategory } from "../../review/model";
import { positions } from "../../review/positions";
import { marks as layMarks, type Mark } from "../../review/view";
import type { ApprovedReview, ReviewConflict, ReviewDraft, WordKind } from "../../types/workspace";
import { ConfirmAbandon } from "./ConfirmAbandon";
import { ConfirmLeave, type Leaving } from "./ConfirmLeave";
import { DiagnosticExport } from "./DiagnosticExport";
import { DocumentView, markAt, type Spot } from "./DocumentView";
import { PassageBubble } from "./PassageBubble";
import { SidePanel, type Tab, type Target } from "./SidePanel";
import { useNamesReview, type NamesReviewCalls } from "./useNamesReview";
import { WordBubble } from "./WordBubble";

const legend: WordCategory[] = ["personne", "lieu", "organisme", "date", "numero", "autre"];
const pageNotes = /\[(?:PASSAGE ILLISIBLE NON TRANSCRIT|ZONE MANUSCRITE NON TRANSCRITE|PAGE NON TRANSCRITE \/ PAGE NOT TRANSCRIBED)\]/g;
const numberNotes = /\[(?:NOMBRE À VÉRIFIER|UN NOMBRE DU PDF N'A PAS ÉTÉ LU ICI)\]/g;
const tabOf = { question: "questions", hidden: "hidden", visible: "visible", oubli: "visible" } as const;

export function NamesReview({ draft, approved, busy, exporting, exportCancelled, error, conflict: refusedAt, context, language,
  onClose, onBack, onExport, onResolveIssue, onSaveDiagnostic, ...calls }: NamesReviewCalls & {
  draft: ReviewDraft;
  approved: ApprovedReview | null;
  busy: boolean;
  exporting: boolean;
  exportCancelled: boolean;
  error: unknown;
  conflict: ReviewConflict | null;
  context?: string;
  language: Language;
  onClose(): void;
  onBack(): void;
  onExport(): void;
  onResolveIssue(): void;
  onSaveDiagnostic?(advanced?: boolean): Promise<boolean>;
}) {
  const texts = textesRevue[language];
  const locked = busy || exporting || approved !== null;
  const [abandoning, setAbandoning] = useState(false);
  const [leaving, setLeaving] = useState<Leaving & { word: Word; fromBubble: boolean } | null>(null);
  const review = useNamesReview({ draft, locked, language, texts, ...calls });
  const { model, pending } = review;
  const { words, questions } = model;
  const text = review.review.text;
  const byId = useMemo(() => new Map(words.map(word => [word.id, word])), [words]);

  const [view, setView] = useState<"original" | "copy">("original");
  const [tab, setTab] = useState<Tab>("questions");
  const [spot, setSpot] = useState<Spot | null>(null);
  const [target, setTarget] = useState<Target | null>(null);
  const [bubble, setBubble] = useState<{ id: string; occurrence: number; key: number } | null>(null);
  const [passage, setPassage] = useState<{ selected?: { from: number; to: number }; anchor?: DOMRect; key: number } | null>(null);
  const [working, setWorking] = useState<ReadonlySet<string>>(new Set());
  const seq = useRef(0);
  const root = useRef<HTMLElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const [first] = useState(() => new Map(words.map(word => [word.id, word])));

  // What was a question keeps its card; what changed is listed as the user's choice.
  const seen = useRef(new Set([...first.values()].filter(word => word.actions.reopen).map(word => word.id)));
  const asked = useMemo(() => {
    for (const word of words) if (word.state === "question") seen.current.add(word.id);
    return new Set(seen.current);
  }, [words]);
  const chosen = useMemo(() => new Set(words.filter(word => {
    const before = first.get(word.id);
    return word.actions.reopen || !before || before.state === "question" || before.state !== word.state;
  }).map(word => word.id)), [words, first]);

  const copy = view === "copy";
  const exact = copy && review.exact !== null;
  const list = useMemo(() => exact ? review.exact! : layMarks(text, words, copy), [exact, review.exact, text, words, copy]);
  const replacements = useMemo(() => {
    const found = new Map(words.flatMap(word => word.replacement ? [[word.id, word.replacement] as const] : []));
    const written = new Set<string>();
    for (const mark of review.exact ?? []) {
      if (!mark.word || mark.replacement === null || written.has(mark.word.id)) continue;
      written.add(mark.word.id);
      found.set(mark.word.id, mark.replacement);
    }
    return found;
  }, [words, review.exact]);

  useLayoutEffect(() => { title.current?.focus(); }, []);

  const next = () => ++seq.current;
  const anchorAt = (word: Word, occurrence: number) => {
    const at = word.occurrences[occurrence];
    return at && root.current ? markAt(root.current.querySelector(".names-text")!, at.from) : null;
  };

  function point(word: Word, occurrence: number) {
    const at = word.occurrences[occurrence];
    if (at) setSpot({ from: at.from, seq: next() });
  }
  function reveal(word: Word, focus: boolean) {
    setTab(asked.has(word.id) || word.state === "question" ? "questions" : tabOf[word.state]);
    setTarget({ id: word.id, seq: next(), focus });
  }
  function open(word: Word, occurrence: number) {
    setPassage(null);
    point(word, occurrence);
    setBubble({ id: word.id, occurrence, key: next() });
  }
  function openMark(mark: Mark) {
    if (!mark.word) return;
    reveal(mark.word, false);
    open(mark.word, mark.occurrence);
  }
  /** From the panel: each click goes to the next place of the word. */
  const last = useRef<{ id: string; occurrence: number } | null>(null);
  function show(word: Word) {
    const occurrence = last.current?.id === word.id ? (last.current.occurrence + 1) % word.occurrences.length : 0;
    last.current = { id: word.id, occurrence };
    setBubble(null);
    point(word, occurrence);
    setTarget({ id: word.id, seq: next(), focus: false });
  }
  function closeBubble(restoreFocus: boolean) {
    const word = bubble && byId.get(bubble.id);
    if (restoreFocus && word) anchorAt(word, bubble.occurrence)?.focus({ preventScroll: true });
    setBubble(null);
  }
  function resolved() {
    if (refusedAt) onResolveIssue();
  }

  /** The focus goes to the next open question, so that the keyboard can go on. */
  const follow = useRef<{ id: string; fromBubble: boolean } | null>(null);
  /** A sensitive value is first shown to the user, who confirms or not. */
  async function ask(word: Word, fromBubble: boolean) {
    const span = word.actions.leave;
    if (pending || locked || !span) return;
    const found = await review.previewLeft(span.start, span.end);
    if (!found) return;
    const offsets = positions(text);
    const written = ({ start, end }: { start: number; end: number }) =>
      text.slice(offsets.units[start], offsets.units[end]);
    setBubble(null);
    setLeaving({ word, fromBubble, shown: found.left.map(written), hidden: found.hidden.map(written) });
  }
  async function act(word: Word, gesture: Gesture, fromBubble = false, confirmed = false) {
    if (pending || locked) return;
    if (gesture.kind === "leave" && !confirmed) return ask(word, fromBubble);
    resolved();
    const at = bubble;
    if (fromBubble) setBubble(null);
    setPassage(null);
    // Seen at once on the card, while the native side computes.
    setWorking(new Set([word.id]));
    follow.current = { id: word.id, fromBubble };
    if (!await review.gesture(word.id, gesture)) {
      follow.current = null;
      if (fromBubble && at) setBubble({ ...at, key: next() });
    }
  }
  useEffect(() => { if (!pending) setWorking(new Set()); }, [pending]);
  async function hidePassage(span: { start: number; end: number }, written: string, category?: WordKind) {
    if (pending || locked) return;
    resolved();
    setPassage(null);
    window.getSelection()?.removeAllRanges();
    await review.hidePassage(span, written, category);
  }
  useEffect(() => {
    const wanted = follow.current;
    if (!wanted) return;
    follow.current = null;
    const word = byId.get(wanted.id);
    if (wanted.fromBubble) {
      if (word) anchorAt(word, 0)?.focus({ preventScroll: true });
      return;
    }
    const open = words.find(entry => entry.state === "question");
    if (tab === "questions") {
      const goal = word?.state === "question" ? word : open ?? word;
      if (goal) setTarget({ id: goal.id, seq: next(), focus: true });
    } else {
      root.current?.querySelector<HTMLElement>("[role=tab][aria-selected=true]")?.focus();
    }
  }, [words]);

  function answerNext() {
    const word = words.find(entry => entry.state === "question");
    if (!word) return;
    setBubble(null);
    setTab("questions");
    point(word, 0);
    setTarget({ id: word.id, seq: next(), focus: true });
  }

  const step = useEffectEvent((back: boolean) => {
    if (locked || pending) return;
    setBubble(null);
    setPassage(null);
    resolved();
    void (back ? review.undo() : review.redo());
  });
  useEffect(() => {
    function shortcut(event: KeyboardEvent) {
      const key = event.key.toLowerCase();
      if (!event.ctrlKey || event.altKey || event.metaKey || event.shiftKey || (key !== "z" && key !== "y")) return;
      // A field keeps its own undo, and a dialog keeps the keyboard.
      const target = event.target as HTMLElement;
      if (target.closest?.("input, textarea, select, [contenteditable]:not([contenteditable=false])")
        || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      step(key === "z");
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, []);

  const { done, forget } = review;
  useEffect(() => {
    if (!done) return;
    const timer = setTimeout(forget, 6000);
    return () => clearTimeout(timer);
  }, [done?.key]);

  // What the reading of a PDF leaves out, said before anything is saved.
  const gaps = draft.ocrReviewed ? text.match(pageNotes)?.length ?? 0 : 0;
  const checks = draft.ocrReviewed ? text.match(numberNotes)?.length ?? 0 : 0;
  const conflict = refusedAt ?? review.conflict;
  const conflictUnit = conflict && words.flatMap(word => word.occurrences.map((at, occurrence) => ({ word, at, occurrence })))
    .find(({ at }) => at.start < conflict.conflict.end && conflict.conflict.start < at.end);
  const errorText = error == null ? null : messageFor(error, texts.saveRefused, true, language);
  const canSave = Boolean(review.prepared && review.exact && !conflict && !pending && !locked);
  const status = approved ? exporting ? texts.saving : texts.approved
    : pending ? texts.working
    : questions ? texts.questionsLeft(questions)
    : canSave ? texts.ready
    : review.prepareError !== undefined || review.readable || conflict ? texts.waiting : texts.checking;
  const shownWord = bubble && byId.get(bubble.id);
  const otherKind = words.some(word => word.state !== "visible" && word.state !== "oubli" && (word.category ?? "autre") === "autre");

  const spoken = import.meta.env.VITE_AUDIO === "1" && draft.format === "audio";
  /** Opens the transcript again, on a word of it when one is given. */
  function editTranscript(span?: { start: number; end: number }) {
    const { units } = positions(text);
    const focus = span && {
      paragraph: text.slice(0, units[span.start]).split("\n\n").length - 1,
      word: text.slice(units[span.start], units[span.end]),
    };
    setBubble(null);
    setPassage(null);
    window.dispatchEvent(new CustomEvent<EditTranscript>(EDIT_TRANSCRIPT, {
      detail: { token: review.review.token, decisions: review.edits.decisions ?? [], focus },
    }));
  }

  return <main ref={root} className="names-review" lang={language} aria-labelledby="names-title"
    onDragOver={event => event.preventDefault()} onDrop={event => event.preventDefault()}>
    <header className="names-head">
      <div className="names-title">
        <h1 id="names-title" ref={title} tabIndex={-1}>{draft.filename}</h1>
        <p>{context && <span>{context} · </span>}<span role="status">{status}</span></p>
      </div>
      {spoken && !approved && <button type="button" className="button" disabled={busy || pending}
        onClick={() => editTranscript()}>{textesEnregistrement(language).edit}</button>}
      {approved ? <>
        <button type="button" className="button" disabled={busy || exporting} onClick={onBack}>{texts.back}</button>
        <button type="button" className="button primary" disabled={busy || exporting} onClick={onExport}>{texts.save}</button>
      </> : <>
        <button type="button" className="button" aria-disabled={!review.canUndo || pending || busy} title="Ctrl+Z"
          onClick={() => { if (review.canUndo) { setBubble(null); setPassage(null); resolved(); void review.undo(); } }}>{texts.undo}</button>
        <button type="button" className="button" aria-disabled={!review.canRedo || pending || busy} title="Ctrl+Y"
          onClick={() => { if (review.canRedo) { setBubble(null); setPassage(null); resolved(); void review.redo(); } }}>{texts.redo}</button>
        {questions ? <button type="button" className="button names-ask" data-opens="" onClick={answerNext}>{texts.answer(questions)}</button>
          : <button type="button" className="button primary" aria-disabled={!canSave}
            onClick={() => { if (canSave) void review.save(); }}>{texts.save}</button>}
        <button type="button" className="text-button names-abandon" disabled={busy || pending}
          onClick={() => review.chose ? setAbandoning(true) : onClose()}>{texts.abandon}</button>
      </>}
    </header>
    <div className="names-body">
      <section className="names-reading" aria-label={texts.document}>
        <div className="names-view">
          <div className="names-switch" role="group" aria-label={texts.display}>
            {(["original", "copy"] as const).map(id => <button key={id} type="button" aria-pressed={view === id}
              onClick={() => { setBubble(null); setPassage(null); setView(id); }}>{texts[id]}</button>)}
          </div>
          {!copy && !approved && review.canHide && <button type="button" className="button" data-opens=""
            aria-disabled={pending || busy} onClick={() => { setBubble(null); setPassage({ key: next() }); }}>{texts.passage.open}</button>}
          <ul className="names-legend">
            {legend.filter(category => category !== "autre" || otherKind)
              .map(category => <li key={category} className={`names-key of-${category}`}>{texts.legend[category]}</li>)}
            <li className="names-key is-question">{texts.toDecide}</li>
            <li className="names-key is-oubli">{texts.miss}</li>
          </ul>
        </div>
        <p id="names-keys" className="sr-only">{texts.keys}</p>
        {draft.format === "pdf" && <div className="names-banner" role="note">
          <span>{texts.pdfCopy}</span>
          {gaps > 0 && <strong>{texts.pdfGaps(gaps)}</strong>}
          {checks > 0 && <strong>{texts.pdfCheck(checks)}</strong>}
          {!!draft.wrappedTablePages?.length && <span>{texts.pdfWrapped(draft.wrappedTablePages.join(", "))}</span>}
        </div>}
        {import.meta.env.VITE_AUDIO === "1" && draft.format === "audio" && <div className="names-banner" role="note">
          <span>{textesEnregistrement(language).copy}</span>
          {draft.recordingLost && <strong>{textesEnregistrement(language)[draft.recordingLost]}</strong>}
        </div>}
        {spoken && !!draft.checkAgain?.length && <p className="names-banner ask" role="status">
          <strong>{textesEnregistrement(language).again}</strong> {draft.checkAgain.join(" · ")}</p>}
        {draft.format === "docx" && <div className="names-banner" role="note">
          <span>{texts.wordCopy}</span>
          {!!draft.wordWarnings?.length && <strong>{texts.wordLeftOut(draft.wordWarnings
            .map(({ kind, occurrences }) =>
              (texts.wordKinds[kind] ?? texts.wordKinds.unrecognized_content)(occurrences))
            .join(", "))}</strong>}
        </div>}
        {copy && !exact && <p className="names-banner ask" role="status">
          <strong>{texts.provisional(questions)}</strong> {texts.provisionalNote}</p>}
        {errorText && <p className="names-banner danger" role="alert">{errorText}</p>}
        {exportCancelled && approved && <p className="names-banner" role="status">{texts.cancelled}</p>}
        {review.refusal && <p className="names-banner danger" role="alert">{review.refusal}</p>}
        {review.dropped > 0 && <p className="names-banner" role="status">{texts.dropped(review.dropped)}</p>}
        {conflict && <div className="names-banner danger" role="alert">
          {texts.conflict(conflictUnit ? conflictUnit.word.text : "…")}
          {conflictUnit && <button type="button" className="text-button" data-opens=""
            onClick={() => { reveal(conflictUnit.word, false); open(conflictUnit.word, conflictUnit.occurrence); }}>{texts.conflictHere}</button>}
        </div>}
        {!approved && review.readable && <div className="names-banner danger" role="alert">
          {texts.readable(review.readable.word.text)}
          <button type="button" className="text-button" data-opens="" onClick={() => {
            const { word, occurrence } = review.readable!;
            reveal(word, false);
            open(word, occurrence);
          }}>{texts.conflictHere}</button>
        </div>}
        {!approved && !conflict && review.answered && review.prepareError !== undefined && <div className="names-banner danger" role="alert">
          {texts.notPrepared}
          {/* The refusal of a copy says nothing more than that. */}
          {review.prepareError !== "invalid_review" && ` ${messageFor(review.prepareError, "", true, language)}`}
          <button type="button" className="text-button" onClick={review.retry}>{texts.retry}</button>
        </div>}
        <DocumentView text={text} marks={list} texts={texts} spot={spot} provisional={copy && !exact} onOpen={openMark}
          onSelect={copy || locked || !review.canHide ? undefined
            : (from, to, anchor) => { setBubble(null); setPassage({ selected: { from, to }, anchor, key: next() }); }} />
      </section>
      <SidePanel text={text} words={words} asked={asked} chosen={chosen} tab={tab} target={target} replacements={replacements}
        texts={texts} busy={pending || busy} working={working} locked={approved !== null} canLeave={review.canLeave} onTab={id => { setTab(id); setTarget(null); }}
        onShow={show} onOpen={word => open(word, 0)} onGesture={(word, gesture) => void act(word, gesture)}
        onHideAll={() => {
          if (pending || locked) return;
          resolved();
          setBubble(null);
          setPassage(null);
          setWorking(new Set(words.filter(word => word.state === "question").map(word => word.id)));
          void review.hideAll();
        }}>
        {onSaveDiagnostic && <DiagnosticExport texts={texts} disabled={busy || pending} onSave={onSaveDiagnostic} />}
      </SidePanel>
    </div>
    {bubble && shownWord && <WordBubble key={bubble.key} word={shownWord} occurrence={bubble.occurrence}
      replacement={replacements.get(shownWord.id)} anchor={() => anchorAt(shownWord, bubble.occurrence)} texts={texts}
      busy={pending || busy} locked={approved !== null} canLeave={review.canLeave} onGesture={gesture => void act(shownWord, gesture, true)}
      spell={spoken ? { label: textesEnregistrement(language).spell,
        open: () => editTranscript(shownWord.occurrences[bubble.occurrence]) } : undefined}
      onStep={by => {
        const occurrence = (bubble.occurrence + by + shownWord.occurrences.length) % shownWord.occurrences.length;
        point(shownWord, occurrence);
        setBubble({ ...bubble, occurrence });
      }}
      onClose={closeBubble} />}
    {passage && !approved && <PassageBubble key={passage.key} text={text} words={words} selected={passage.selected}
      anchor={passage.anchor} texts={texts} busy={pending || busy} onPreview={review.preview} suggestedAt={review.model.suggestedAt}
      onHide={(span, written, category) => void hidePassage(span, written, category)} onClose={() => setPassage(null)} />}
    {leaving && <ConfirmLeave leaving={leaving} texts={texts} busy={busy || pending} onStay={() => setLeaving(null)}
      onLeave={() => { setLeaving(null); void act(leaving.word, { kind: "leave" }, leaving.fromBubble, true); }} />}
    {abandoning && <ConfirmAbandon texts={texts} busy={busy || pending} onStay={() => setAbandoning(false)}
      onAbandon={() => { setAbandoning(false); onClose(); }} />}
    {done && <div className="names-toast" role="status">
      <span>{done.text}</span>
      {review.canUndo && !approved && <button type="button" onClick={() => { forget(); setBubble(null); void review.undo(); }}>{texts.undo}</button>}
    </div>}
  </main>;
}
