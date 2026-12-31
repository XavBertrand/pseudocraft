/**
 * The right side of the message screen, and its questions. It drives the same
 * review as a document: same words, same gestures, same native checks.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import type { Language } from "../../lib/textes";
import { textesMessage } from "../../lib/textesMessage";
import { textesRevue } from "../../lib/textesRevue";
import type { Gesture, Word } from "../../review/model";
import { positions } from "../../review/positions";
import { marks as layMarks, type Mark } from "../../review/view";
import type { CaseBackend, CaseSelection, MessageAnswer, PreparedMessage, ReviewEdits } from "../../types/workspace";
import { ConfirmLeave, type Leaving } from "../names/ConfirmLeave";
import { useNamesReview } from "../names/useNamesReview";
import { WordBubble } from "../names/WordBubble";
import { Categories, HideAs, NameChoices, WordNotes } from "../names/WordMenu";

/** What the user chose, kept when the same message is prepared again. */
export interface Choices {
  gestures: { id: string; gesture: Gesture }[];
  /** Words the user decided to leave visible. */
  left: Set<string>;
}

export function MessageResult({ backend, selection, language, message, stale, busy, choices, header, copied, changed,
  saved, onAgain, onHeader, onAnswer, onCopy, onChange, onRestore }: {
  backend: CaseBackend;
  selection: CaseSelection;
  language: Language;
  message: PreparedMessage;
  /** The text on the left is no longer the one shown here. */
  stale: boolean;
  busy: boolean;
  choices: Choices;
  header: boolean;
  copied: boolean;
  changed: boolean;
  /** Already copied: a new choice starts from a new preparation. */
  saved: boolean;
  onAgain(moved: boolean): void;
  onHeader(value: boolean): void;
  onAnswer(answer: MessageAnswer): void;
  onCopy(edits: ReviewEdits, stamp: string): Promise<void>;
  /** A choice changed what would be copied. */
  onChange(): void;
  onRestore(): void;
}) {
  const texts = textesMessage[language];
  const shared = textesRevue[language];
  const draft = message.review;
  const locked = busy || stale;
  const review = useNamesReview({
    draft, locked, language, texts: shared,
    onDecideNames: backend.decideNames && ((actions, decisions) =>
      backend.decideNames!(selection, draft.token, revision.current, actions, decisions).then(result => {
        revision.current = result.review.names!.revision;
        return result;
      })),
    onPreviewLeft: backend.previewLeftValue && ((actions, start, end) =>
      backend.previewLeftValue!(selection, draft.token, revision.current, actions, start, end)),
    onPrepare: backend.prepareReview && (edits => backend.prepareReview!(selection, draft.token, edits)),
    onApprove: async (edits, _direct, stamp) => { await onCopy(edits, stamp!); return undefined; },
  });
  const revision = useRef(draft.names?.revision ?? "");
  const { model, pending } = review;
  const { words } = model;
  const text = review.review.text;

  const [left, setLeft] = useState<ReadonlySet<string>>(() => new Set(choices.left));
  const [bubble, setBubble] = useState<{ id: string; occurrence: number; key: number } | null>(null);
  const [leaving, setLeaving] = useState<Leaving & { word: Word } | null>(null);
  const [correcting, setCorrecting] = useState<string | null>(null);
  const seq = useRef(0);
  const root = useRef<HTMLDivElement>(null);

  // The case moved while the message was open.
  useEffect(() => { if (review.prepareError === "stale_revision") onAgain(true); }, [review.prepareError]);

  // Prepared again: the choices already made are applied one at a time.
  const replay = useRef([...choices.gestures]);
  useEffect(() => {
    if (pending || locked) return;
    for (let next = replay.current.shift(); next; next = replay.current.shift()) {
      if (model.apply(next.id, next.gesture)) {
        void review.gesture(next.id, next.gesture);
        return;
      }
    }
  }, [pending, locked, model]);

  const suspect = (word: Word) => word.state === "oubli" && message.suspects.includes(word.text) && !left.has(word.text);
  const asked = words.filter(word => word.state === "question" || suspect(word));
  const open = message.questions.length + asked.length;

  const list = useMemo(() => review.exact ?? layMarks(text, words, true), [text, words, review.exact]);
  const real = (mark: Mark) => text.slice(mark.from, mark.to);

  function leave(word: Word) {
    if (saved) {
      choices.left.add(word.text);
      onChange();
      onAgain(false);
      return;
    }
    choices.left.add(word.text);
    setLeft(new Set(choices.left));
    setBubble(null);
    onChange();
  }
  async function act(word: Word, gesture: Gesture, confirmed = false) {
    if (pending || locked) return;
    if (gesture.kind === "leave" && !confirmed) {
      const span = word.actions.leave;
      if (!span) return;
      const found = await review.previewLeft(span.start, span.end);
      if (!found) return;
      const offsets = positions(text);
      const written = ({ start, end }: { start: number; end: number }) => text.slice(offsets.units[start], offsets.units[end]);
      setBubble(null);
      setLeaving({ word, shown: found.left.map(written), hidden: found.hidden.map(written) });
      return;
    }
    setBubble(null);
    setCorrecting(null);
    choices.left.delete(word.text);
    setLeft(new Set(choices.left));
    choices.gestures.push({ id: word.id, gesture });
    onChange();
    if (saved) return onAgain(false);
    if (!await review.gesture(word.id, gesture)) choices.gestures.pop();
  }

  const ready = !stale && !pending && !open && Boolean(review.prepared && review.exact);
  const nothing = !open && review.prepared !== undefined && review.prepared.replacements.length === 0;
  const byId = new Map(words.map(word => [word.id, word]));
  const shownWord = bubble && byId.get(bubble.id);
  const anchor = (word: Word, occurrence: number) =>
    root.current?.querySelector<HTMLElement>(`[data-from="${word.occurrences[occurrence]?.from}"]`) ?? null;

  const pieces = [];
  let end = 0;
  for (const mark of list) {
    pieces.push(text.slice(end, mark.from));
    end = mark.to;
    const word = mark.word;
    const hidden = mark.replacement !== null;
    const asking = mark.state === "question" || (word !== undefined && suspect(word));
    const written = mark.replacement ?? real(mark);
    const said = hidden ? texts.insteadOf(written, real(mark))
      : [written, shared.states[asking ? "question" : mark.state]].join(", ");
    pieces.push(<button key={mark.from} type="button" data-from={mark.from} data-opens="" aria-label={said}
      data-real={hidden ? real(mark) : undefined} disabled={stale}
      className={`names-mark message-mark is-${asking ? "question" : mark.state}${mark.category ? ` of-${mark.category}` : ""}`}
      onClick={() => word && setBubble({ id: word.id, occurrence: mark.occurrence, key: ++seq.current })}>{written}</button>);
  }
  pieces.push(text.slice(end));

  function card(word: Word) {
    const question = shared.question(word.text, word.category ?? "personne");
    const folded = correcting === word.id;
    const gesture: Gesture | null = word.actions.keep ? { kind: "keep" } : word.actions.leave ? { kind: "leave" } : null;
    return <li key={word.id} className="names-card" aria-label={question}>
      <strong>{question}</strong>
      {/* The one list of categories of the names review, where nothing gives one. */}
      {word.choose && <HideAs texts={shared} busy={pending || busy} more={folded} onMore={() => setCorrecting(word.id)}
        onHide={category => void act(word, category ? { kind: "category", category } : { kind: "hide" })} />}
      <div className="names-card-actions">
        {!word.choose && <button type="button" className="button primary" aria-disabled={pending || busy}
          onClick={() => void act(word, suspect(word) && word.kind === null
            // What the question asks: a person.
            ? { kind: "category", category: "person" } : { kind: "hide" })}>{shared.hide}</button>}
        {(suspect(word) || gesture) && <button type="button" className="button" aria-disabled={pending || busy}
          onClick={() => { if (suspect(word)) leave(word); else void act(word, gesture!); }}>{shared.keep}</button>}
        {!word.choose && <button type="button" className="text-button" aria-expanded={folded}
          onClick={() => setCorrecting(folded ? null : word.id)}>{shared.changeCategory}</button>}
      </div>
      <WordNotes word={word} texts={shared} />
      {folded && <>
        {!word.choose && <Categories word={word} texts={shared} busy={pending || busy} onGesture={next => void act(word, next)} />}
        <NameChoices word={word} texts={shared} busy={pending || busy} onGesture={next => void act(word, next)} />
      </>}
    </li>;
  }

  const trouble = review.refusal ?? (review.conflict ? shared.waiting
    : review.readable ? shared.readable(review.readable.word.text)
      : review.answered && review.prepareError !== undefined ? shared.notPrepared : null);

  return <>
    {!stale && open > 0 && <section className="message-questions names-review" aria-label={texts.questions(open)}>
      <h3 role="status">{texts.questions(open)}</h3>
      <ul className="names-cards">
        {message.questions.map(question => <li key={question.id} className="names-card">
          <strong>{question.kind === "near" ? texts.near(question.typed, question.known!)
            : question.kind === "taken" ? texts.taken(question.typed, question.known!)
            : question.kind === "file" ? texts.file(question.typed, question.known!) : texts.lower(question.typed)}</strong>
          <div className="names-card-actions">
            <button type="button" className="button primary" disabled={locked || pending}
              onClick={() => onAnswer({ id: question.id, yes: true })}>
              {question.kind === "near" ? texts.nearYes(question.known!)
                : question.kind === "taken" ? texts.nearYes(question.known!) : shared.hide}</button>
            <button type="button" className="button" disabled={locked || pending}
              onClick={() => onAnswer({ id: question.id, yes: false })}>
              {question.kind === "near" ? texts.nearNo : question.kind === "taken" ? texts.takenNo : shared.keep}</button>
          </div>
        </li>)}
        {asked.map(card)}
      </ul>
    </section>}
    <div ref={root} className={`text-column message-result names-review${stale ? " stale" : ""}`}>
      <p className="text-label" id="message-output-label">{texts.output}</p>
      {stale && <p className="feedback message-stale" role="status">{texts.stale}</p>}
      <div className="text-output" role="region" aria-labelledby="message-output-label" aria-busy={pending} tabIndex={0}>
        {header && <p className="message-header"><span>{texts.header}</span>
          <button type="button" aria-label={texts.removeHeader} title={texts.removeHeader} disabled={stale}
            onClick={() => onHeader(false)}>×</button></p>}
        <div className="message-text">{pieces}</div>
      </div>
      {!header && <button type="button" className="text-button message-add" disabled={stale}
        onClick={() => onHeader(true)}>{texts.addHeader}</button>}
      {!stale && <div className="message-notes">
        {nothing && <p role="status">{texts.nothing}</p>}
        {message.kept.length > 0 && <p>{texts.kept(message.kept)}</p>}
        {changed && <p role="status">{texts.changed}</p>}
        {trouble && <p className="error" role="alert">{trouble}
          {review.prepareError !== undefined && <> <button type="button" className="text-button" onClick={review.retry}>{shared.retry}</button></>}</p>}
      </div>}
      <div className="copy-row">
        <p className="feedback" role="status">{copied && !stale ? <>{texts.copied}{" "}
          <button type="button" className="text-button" onClick={onRestore}>{texts.restore}</button></>
          : ready ? texts.ready : ""}</p>
        <button type="button" className="button primary" disabled={!ready || busy} onClick={() => void review.save()}>{texts.copy}</button>
      </div>
    </div>
    {bubble && shownWord && !stale && <WordBubble key={bubble.key} word={shownWord} occurrence={bubble.occurrence}
      replacement={list.find(mark => mark.word?.id === shownWord.id && mark.replacement !== null)?.replacement ?? shownWord.replacement}
      anchor={() => anchor(shownWord, bubble.occurrence)} texts={shared} busy={pending || busy} locked={false}
      canLeave={review.canLeave} onGesture={gesture => void act(shownWord, gesture)}
      onStep={by => setBubble({ ...bubble,
        occurrence: (bubble.occurrence + by + shownWord.occurrences.length) % shownWord.occurrences.length })}
      onClose={restore => { if (restore) anchor(shownWord, bubble.occurrence)?.focus(); setBubble(null); }} />}
    {leaving && <ConfirmLeave leaving={leaving} texts={shared} busy={busy || pending} onStay={() => setLeaving(null)}
      onLeave={() => { setLeaving(null); void act(leaving.word, { kind: "leave" }, true); }} />}
  </>;
}
