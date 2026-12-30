/**
 * The state of a names review: the native review, the history of choices and the
 * exact preparation. One native call at a time, and nothing changes on refusal.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { messageFor } from "../../lib/backend";
import type { TextesRevue } from "../../lib/textesRevue";
import type { Language } from "../../lib/textes";
import { initialHistory, needsNative, record, redo, settle, undo, type History } from "../../review/history";
import { decisionsFor, reviewModel, type Gesture } from "../../review/model";
import { exactMarks, uncovered } from "../../review/view";
import type { AliasKind } from "../../review/categories";
import type {
  LeftValue, NameAction, NameDecisionResult, PreparedReview, ReviewDecision, ReviewDraft, ReviewEdits, ReviewPreparation,
} from "../../types/workspace";

export interface NamesReviewCalls {
  onDecideNames?(nameDecisions: NameAction[], decisions: (ReviewDecision | { action: "automatic" })[]): Promise<NameDecisionResult>;
  onPreviewPassage?(nameDecisions: NameAction[], start: number, end: number): Promise<{ start: number; end: number }[]>;
  onPreviewLeft?(nameDecisions: NameAction[], start: number, end: number): Promise<LeftValue>;
  onPrepare?(edits: ReviewEdits): Promise<ReviewPreparation>;
  onApprove(edits: ReviewEdits, direct: boolean, stamp?: string): void | Promise<PreparedReview | undefined>;
}

/** What a successful change says. */
export interface Done { text: string; key: number }

export function useNamesReview({ draft, locked, language, texts, onDecideNames, onPreviewPassage, onPreviewLeft, onPrepare, onApprove }: NamesReviewCalls & {
  draft: ReviewDraft;
  /** Nothing can change: the parent is working, or the copy is already approved. */
  locked: boolean;
  language: Language;
  texts: TextesRevue;
}) {
  const [state, setState] = useState(() => ({ review: draft, history: initialHistory(draft) }));
  const [pending, setPending] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const [dropped, setDropped] = useState(0);
  const [done, setDone] = useState<Done | null>(null);
  const calling = useRef(false);
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  /** Native calls wait for each other: a preparation and a choice never overlap. */
  function serial<T>(work: () => Promise<T>) {
    const next = queue.current.then(work);
    queue.current = next.catch(() => {});
    return next;
  }

  const { review, history } = state;
  const model = useMemo(() => reviewModel(review, history.present), [review, history.present]);

  const edits = useMemo<ReviewEdits>(() => ({
    excluded: [], added: [],
    ...((review.identifierReviews?.length ?? 0) > 0 && { decisions: decisionsFor(review, history.present) }),
    ...(history.present.actions.length > 0 && { nameDecisions: history.present.actions }),
  }), [review, history.present]);
  /** Everything the native side requires before it prepares anything. */
  const answered = model.questions === 0
    && (edits.decisions ?? []).every(decision => decision.action !== "automatic")
    && !review.names?.names.some(name => name.status === "ask");

  /** `selected`: the change is a passage the user selected. */
  async function move(next: History, message: string, selected = false) {
    if (calling.current || locked || next === history) return false;
    setRefusal(null);
    setDropped(0);
    const say = () => {
      setChose(true);
      setDone(previous => ({ text: message, key: (previous?.key ?? 0) + 1 }));
    };
    if (!needsNative(history.present, next.present)) {
      setState({ review, history: next });
      say();
      return true;
    }
    if (!onDecideNames) return false;
    calling.current = true;
    setPending(true);
    setDone(null);
    const sent = decisionsFor(review, next.present);
    try {
      const result = await serial(() => onDecideNames(next.present.actions, sent));
      // A reply about a review which is no longer shown is dropped.
      if (!alive.current) return false;
      const settled = settle(next, review, sent, result);
      setState({ review: result.review, history: settled.history });
      setDropped(Math.max(settled.abandoned, result.droppedDecisions));
      say();
      return true;
    } catch (error) {
      if (alive.current) setRefusal(selected && error === "invalid_review" ? texts.badSelection
        : messageFor(error, texts.refused, true, language));
      return false;
    } finally {
      calling.current = false;
      if (alive.current) setPending(false);
    }
  }

  const [preparation, setPreparation] = useState<{ edits: ReviewEdits; result?: ReviewPreparation; error?: unknown }>();
  const [attempts, setAttempts] = useState(0);
  const prepare = useRef(onPrepare);
  prepare.current = onPrepare;
  const canPrepare = Boolean(onPrepare);
  useEffect(() => {
    if (!canPrepare || locked || pending || !answered) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    function fetch(attempt: number) {
      timer = setTimeout(() => {
        void serial(async () => cancelled ? undefined : prepare.current!(edits)).then(result => {
          if (!cancelled && result) setPreparation({ edits, result });
        }, error => {
          if (cancelled) return;
          if (error === "busy" && attempt < 4) fetch(attempt + 1);
          else setPreparation({ edits, error });
        });
      }, attempt === 0 ? 100 : 150 * attempt);
    }
    fetch(0);
    return () => { cancelled = true; clearTimeout(timer); };
  }, [canPrepare, edits, locked, pending, answered, attempts]);

  const current = preparation?.edits === edits ? preparation : undefined;
  const prepared = current?.result && "prepared" in current.result ? current.result.prepared : undefined;
  const exact = useMemo(() => prepared ? exactMarks(review.text, model.words, prepared.replacements) : null,
    [review.text, model, prepared]);

  const readable = useMemo(() => prepared && !exact ? uncovered(review.text, model.words, prepared.replacements) : null,
    [review.text, model, prepared, exact]);
  /** A choice made here, or found in the review: abandoning would lose it. */
  const [chose, setChose] = useState(() => history.present.actions.length > 0 || history.present.answers.length > 0);

  async function save() {
    if (!prepared || !exact || locked || pending) return;
    const refreshed = await onApprove(edits, true, prepared.stamp);
    if (refreshed && alive.current) setPreparation({ edits, result: { prepared: refreshed } });
  }

  return {
    review, model, pending, refusal, dropped, done, edits, answered, prepared, exact,
    conflict: current?.result && "conflict" in current.result ? current.result : null,
    prepareError: current?.error ?? (prepared && !exact && !readable ? "integrity" : undefined),
    readable, chose,
    retry: () => { setPreparation(undefined); setAttempts(count => count + 1); },
    canUndo: history.past.length > 0, canRedo: history.future.length > 0,
    undo: () => move(undo(history), texts.done.undone),
    redo: () => move(redo(history), texts.done.redone),
    gesture(id: string, gesture: Gesture) {
      const next = model.apply(id, gesture);
      const word = model.words.find(entry => entry.id === id);
      if (!next || !word) return Promise.resolve(false);
      const said = gesture.kind === "category"
        ? texts.done.category(word.text, texts.sort[gesture.category]) : texts.done[gesture.kind](word.text);
      return move(record(history, next), said);
    },
    hideAll() {
      const next = model.hideAll();
      return next ? move(record(history, next), texts.done.all(model.questions)) : Promise.resolve(false);
    },
    canHide: Boolean(onPreviewPassage),
    canLeave: Boolean(onPreviewLeft),
    /** What leaving this value would show. Changes nothing; says why it cannot. */
    previewLeft: (start: number, end: number) => serial(() => onPreviewLeft!(history.present.actions, start, end))
      .catch(error => {
        if (alive.current) setRefusal(messageFor(error, texts.refused, true, language));
        return null;
      }),
    /** What the native side would mask for these bytes. Changes nothing. */
    preview: (start: number, end: number) => serial(() => onPreviewPassage!(history.present.actions, start, end)),
    hidePassage: (span: { start: number; end: number }, written: string, category?: AliasKind) =>
      move(record(history, model.hidePassage(span, category)), texts.done.hide(written), true),
    save,
    forget: () => setDone(null),
  };
}
