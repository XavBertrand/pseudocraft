import { Fragment, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Check, FileText, ShieldAlert } from "lucide-react";
import { englishReviewErrors, reviewStrings, type ReviewLanguage } from "./reviewStrings";
import { messageFor } from "../lib/backend";
import type {
  ApprovedReview, ManualSpan, PendingOccurrence, ReviewConflict, ReviewDecision, ReviewDraft, ReviewEdits, ServiceError,
} from "../types/workspace";

type Range = Pick<ManualSpan, "start" | "end">;
type Copy = typeof reviewStrings[ReviewLanguage];
type Occurrence = PendingOccurrence & { index: number; line: number; page?: number; value: string };
type Automatic = ReviewDraft["entities"][number];

const priority = { identity_conflict: 0, ambiguous_identity: 1, identifier: 2 };

function positions(text: string) {
  const bytes = new Uint32Array(text.length + 1);
  const units = new Uint32Array(text.length * 3 + 1);
  let offset = 0;
  let index = 0;
  for (const character of text) {
    units[offset] = index;
    bytes[index] = offset + 1; // zero marks the middle of a surrogate pair
    const value = character.codePointAt(0)!;
    offset += value < 0x80 ? 1 : value < 0x800 ? 2 : value < 0x10000 ? 3 : 4;
    index += character.length;
  }
  units[offset] = index;
  bytes[index] = offset + 1;
  return { bytes, units };
}

function selectedUnits(root: HTMLElement) {
  const selected = window.getSelection();
  if (!selected || selected.rangeCount !== 1 || selected.isCollapsed) return null;
  const range = selected.getRangeAt(0);
  if (!root.contains(range.startContainer) || !root.contains(range.endContainer)) return null;
  const prefix = document.createRange();
  prefix.selectNodeContents(root);
  prefix.setEnd(range.startContainer, range.startOffset);
  const start = prefix.toString().length;
  return [start, start + range.toString().length] as const;
}

function locateLine(lines: number[], index: number) {
  let first = 0;
  let last = lines.length;
  while (first + 1 < last) {
    const middle = Math.floor((first + last) / 2);
    if (lines[middle] <= index) first = middle;
    else last = middle;
  }
  return first + 1;
}

function location(copy: Copy, line: number, page?: number) {
  return page === undefined ? copy.line(line) : `${copy.page(page)} · ${copy.line(line)}`;
}

function Excerpt({ text, start, end }: Range & { text: string }) {
  const lineStart = start === 0 ? 0 : text.lastIndexOf("\n", start - 1) + 1;
  const lineEnd = text.indexOf("\n", end);
  const first = Math.max(start - 90, lineStart);
  const last = Math.min(end + 90, lineEnd < 0 ? text.length : lineEnd);
  const before = `${first > lineStart ? "…" : ""}${text.slice(first, start)}`;
  const value = end - start <= 200 ? text.slice(start, end)
    : `${text.slice(start, start + 135)}…${text.slice(end - 54, end)}`;
  const after = `${text.slice(end, last)}${last < (lineEnd < 0 ? text.length : lineEnd) ? "…" : ""}`;
  return <blockquote className="review-excerpt">{before}<mark>{value}</mark>{after}</blockquote>;
}

function identifierGroup(item: Occurrence) {
  if (item.reason !== "identifier" || (item.category !== "iban" && item.category !== "nir")) return null;
  const normalized = item.value.replace(/[\s\u00a0\u202f]/gu, "").toUpperCase();
  const validShape = item.category === "iban"
    ? /^FR[0-9]{12}[A-Z0-9]{11}[0-9]{2}$/.test(normalized)
    : /^[1-8][0-9]{4}(?:2[AB]|[0-9]{2})[0-9]{8}$/.test(normalized);
  return validShape ? normalized : null;
}

function matchingPassages(current: Occurrence, occurrences: Occurrence[], decisions: Record<number, ReviewDecision>) {
  if (!current.candidates.length || !current.candidates.every((candidate) => candidate.compatible)) return [];
  return occurrences.filter((item) =>
    item.index !== current.index && !decisions[item.index] && item.reason === current.reason
      && item.category === current.category && item.value === current.value
      && item.candidates.length === current.candidates.length
      && item.candidates.every((candidate, i) => candidate.compatible && candidate.id === current.candidates[i].id));
}

function ReviewError({ text }: { text: string | null }) {
  return text && <p className="feedback error" role="alert">{text}</p>;
}

function DecisionCard({ item, choices, decision, text, units, copy, busy, identifierCopies, heading, onChoose, onLinkAll }: {
  item: Occurrence;
  choices: Occurrence[];
  decision?: ReviewDecision;
  text: string;
  units: Uint32Array;
  copy: Copy;
  busy: boolean;
  identifierCopies: number;
  heading: RefObject<HTMLHeadingElement | null>;
  onChoose(decision: ReviewDecision): void;
  onLinkAll(id: number): void;
}) {
  const isIdentifier = item.reason === "identifier";
  const reason = isIdentifier ? copy.identifier : item.reason === "identity_conflict" ? copy.conflict : copy.ambiguous;
  return <section className="review-card" aria-labelledby="review-decision-heading">
    <div className="review-card-meta">
      <span>{reason} · {copy.categories[item.category]} · {location(copy, item.line, item.page)}</span>
      {decision && <span className="review-decided"><Check size={15} aria-hidden="true" />{copy.resolved}</span>}
    </div>
    <h2 ref={heading} id="review-decision-heading" tabIndex={-1}>{isIdentifier ? copy.replaceQuestion : copy.who}</h2>
    <Excerpt text={text} start={units[item.start]} end={units[item.end]} />
    {identifierCopies > 1 && <p>{copy.identifierCopies(identifierCopies)}</p>}
    <div className="review-candidates">
      {item.candidates.map((candidate, index) => <button key={candidate.id} type="button" className="review-choice"
        aria-pressed={decision?.action === "link" && decision.candidate === index} disabled={busy}
        onClick={() => onChoose({ action: "link", candidate: index })}>
        <strong>{copy.link(candidate.original)}</strong>
        <span>{copy.pseudonym(candidate.pseudonym)}</span>
        {candidate.saved && <small>{copy.saved}</small>}
      </button>)}
      <button type="button" className="review-choice" disabled={busy}
        aria-pressed={decision?.action === (isIdentifier ? "substitute" : "separate")}
        onClick={() => onChoose({ action: isIdentifier ? "substitute" : "separate" })}>
        <strong>{isIdentifier ? copy.substitute : copy.separate}</strong>
      </button>
    </div>
    {choices.length > 0 && <details className="review-disclosure">
      <summary>{copy.related(choices.length + 1)}</summary>
      <p>{copy.relatedHint}</p>
      <ul className="review-occurrences">
        {[item, ...choices].sort((a, b) => a.start - b.start).map((other) => <li key={other.start}>
          <small>{location(copy, other.line, other.page)}</small>
          <Excerpt text={text} start={units[other.start]} end={units[other.end]} />
        </li>)}
      </ul>
      <div className="review-controls">
        {item.candidates.map((candidate) => <button key={candidate.id} type="button" className="button" disabled={busy}
          onClick={() => onLinkAll(candidate.id)}>{copy.applyAll(candidate.original, choices.length + 1)}</button>)}
      </div>
    </details>}
    <div className="review-disclosure">
      <p className="review-privacy" id="review-keep-warning">
        <ShieldAlert size={18} aria-hidden="true" />{copy.keepWarning}
      </p>
      {decision?.action !== "keep" && <button type="button" className="button" disabled={busy}
        aria-describedby="review-keep-warning" onClick={() => onChoose({ action: "keep" })}>
        {copy.keepClear}
      </button>}
    </div>
  </section>;
}

function AutomaticList({ groups, draft, excluded, separated, offsets, lines, copy, busy, onToggle, disclosure }: {
  groups: Automatic[][];
  draft: ReviewDraft;
  excluded: ReadonlySet<number>;
  separated: readonly number[];
  offsets: Uint32Array;
  lines: number[];
  copy: Copy;
  busy: boolean;
  onToggle(index: number, include: boolean): void;
  disclosure: RefObject<HTMLDetailsElement | null>;
}) {
  const [open, setOpen] = useState(false);
  return <details ref={disclosure} className="review-card review-disclosure" onToggle={(event) => setOpen(event.currentTarget.open)}>
    <summary>{copy.automatic} <span className="review-meta">{copy.occurrences(draft.entities.length)}</span></summary>
    {open && <ul className="review-automatic">
      {groups.map((group) => {
        const sample = group[0];
        const description = draft.text.slice(offsets[sample.start], offsets[sample.end]);
        return <li key={sample.index}>
          <details className="review-disclosure">
            <summary><strong>{description}</strong> {sample.pseudonym && <span>→ {sample.pseudonym}</span>}
              {" "}<span className="review-meta">{copy.occurrences(group.length)}</span></summary>
            <ul className="review-occurrences">
              {group.map((item) => {
                const start = offsets[item.start];
                const end = offsets[item.end];
                const line = locateLine(lines, start);
                const name = copy.include(draft.text.slice(start, end), line);
                return <li key={item.index}>
                  <label className="review-check"><input type="checkbox" checked={!excluded.has(item.index)} disabled={busy}
                    onChange={(event) => onToggle(item.index, event.target.checked)} />
                    <span>{name}{item.pseudonym && !separated.includes(item.index) && <> → {item.pseudonym}</>}</span></label>
                  {draft.pageStarts && <small>{copy.page(locateLine(draft.pageStarts, item.start))}</small>}
                  <Excerpt text={draft.text} start={start} end={end} />
                  {excluded.has(item.index) && <p className="review-privacy">{copy.keepWarning}</p>}
                </li>;
              })}
            </ul>
          </details>
        </li>;
      })}
    </ul>}
  </details>;
}

export function ReviewWorkspace({ draft, approved, filename, busy, exporting, previewRequested, error, conflict, context,
  exportCancelled, language, onLanguage, onClose, onApprove, onBack, onFilename, onExport, onResolveIssue,
}: {
  draft: ReviewDraft;
  approved: ApprovedReview | null;
  filename: string;
  busy: boolean;
  exporting: boolean;
  previewRequested: boolean;
  exportCancelled: boolean;
  error: unknown;
  conflict: ReviewConflict | null;
  context?: string;
  language: ReviewLanguage;
  onLanguage(language: ReviewLanguage): void;
  onClose(): void;
  onApprove(edits: ReviewEdits, direct: boolean): void;
  onBack(): void;
  onFilename(name: string): void;
  onExport(): void;
  onResolveIssue(): void;
}) {
  const copy = reviewStrings[language];
  const pdfOutput = draft.ocrReviewed && /\.pdf$/i.test(filename.trim());
  const markdownOutput = draft.ocrReviewed && /\.md$/i.test(filename.trim());
  const body = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const source = useRef<HTMLPreElement>(null);
  const savedSelection = useRef<readonly [number, number] | null>(null);
  const [view, setView] = useState<"decisions" | "text">("decisions");
  const [excluded, setExcluded] = useState<number[]>([]);
  const [added, setAdded] = useState<ReviewEdits["added"]>([]);
  const [separated, setSeparated] = useState<number[]>([]);
  const [decisions, setDecisions] = useState<Record<number, ReviewDecision>>({});
  const [index, setIndex] = useState<number>();
  const [category, setCategory] = useState<ManualSpan["category"]>("person");
  const [localError, setLocalError] = useState<"noSelection" | "invalidSelection" | null>(null);
  const offsets = useMemo(() => positions(draft.text), [draft.text]);
  const lines = useMemo(() => [0, ...Array.from(draft.text.matchAll(/\n/g), ({ index }) => index + 1)], [draft.text]);
  const groups = useMemo(() => {
    const byIdentity = new Map<string, Automatic[]>();
    for (const entity of draft.entities) {
      const key = entity.group === undefined ? `item-${entity.index}` : `group-${entity.group}`;
      const group = byIdentity.get(key) ?? [];
      group.push(entity);
      byIdentity.set(key, group);
    }
    return [...byIdentity.values()];
  }, [draft.entities]);
  const pending = draft.identifierReviews ?? [];
  const occurrences = useMemo(() => (draft.identifierReviews ?? []).map((item, index) => ({
    ...item, index, line: locateLine(lines, offsets.units[item.start]),
    page: draft.pageStarts ? locateLine(draft.pageStarts, item.start) : undefined,
    value: draft.text.slice(offsets.units[item.start], offsets.units[item.end]),
  })).sort((a, b) => priority[a.reason] - priority[b.reason] || a.start - b.start),
  [draft.identifierReviews, draft.pageStarts, draft.text, lines, offsets]);
  const unresolved = occurrences.filter((item) => !decisions[item.index]);
  const current = occurrences.find((item) => item.index === index) ?? occurrences[0];
  const compatible = current ? matchingPassages(current, occurrences, decisions) : [];
  const group = current ? identifierGroup(current) : null;
  const sameIdentifier = group === null ? [] : occurrences.filter((item) =>
    item.index !== current.index && item.category === current.category && identifierGroup(item) === group);
  const omitted = new Set(excluded);
  const automatic = draft.entities.filter(({ index }) => !omitted.has(index));
  const active = [...automatic, ...pending.filter((_, i) => decisions[i] && decisions[i].action !== "keep"), ...added];
  const range = conflict?.conflict;
  const affected = (item: ManualSpan) => item.start === range?.start && item.end === range.end;
  const issueAdded = added.findIndex(affected);
  const issueAutomatic = automatic.find(affected);
  const issuePending = occurrences.find(affected);
  const issueCategory = added[issueAdded]?.category ?? issueAutomatic?.category;
  const canSeparate = issueCategory === "person" || issueCategory === "organization";
  const showIssue = range && (issueAdded >= 0 || issueAutomatic || issuePending);
  const stage = approved ? "preview" : view;
  useLayoutEffect(() => {
    title.current?.focus();
    if (body.current) body.current.scrollTop = 0;
  }, [stage]);
  const cardAnchor = useRef<HTMLDivElement>(null);
  const decisionHeading = useRef<HTMLHeadingElement>(null);
  const automaticList = useRef<HTMLDetailsElement>(null);
  const previewButton = useRef<HTMLButtonElement>(null);
  const directButton = useRef<HTMLButtonElement>(null);
  const focusAfterUpdate = useRef<"decision" | "preview" | "automatic" | null>(null);
  const previewDisabled = busy || Boolean(showIssue) || (active.length === 0 && unresolved.length === 0);
  const directDisabled = previewDisabled || Boolean(conflict) || unresolved.length > 0;
  const position = current ? occurrences.indexOf(current) : -1;
  useLayoutEffect(() => {
    const target = focusAfterUpdate.current;
    focusAfterUpdate.current = null;
    if (target === "preview" && !directDisabled) {
      directButton.current?.focus();
    } else if (target === "preview" && !previewDisabled) {
      previewButton.current?.focus();
    } else if (target === "decision" || target === "preview") {
      cardAnchor.current?.scrollIntoView?.({ block: "start" });
      decisionHeading.current?.focus({ preventScroll: true });
    } else if (target === "automatic" && automaticList.current) {
      automaticList.current.open = true;
      automaticList.current.querySelector("summary")?.focus();
    }
  });

  function jumpTo(index: number) {
    focusAfterUpdate.current = "decision";
    setIndex(index);
    setLocalError(null);
    setView("decisions");
  }

  function go(direction: -1 | 1) {
    const target = occurrences[position + direction];
    if (target) jumpTo(target.index);
  }

  function resolve(next: Record<number, ReviewDecision>) {
    setLocalError(null);
    setDecisions(next);
    const target = [...occurrences.slice(position + 1), ...occurrences.slice(0, position)]
      .find((item) => !next[item.index]);
    if (target) jumpTo(target.index);
    else focusAfterUpdate.current = "preview";
  }

  function showAutomatic() {
    clearSelection();
    if (automaticList.current) {
      automaticList.current.open = true;
      automaticList.current.querySelector("summary")?.focus();
    } else {
      focusAfterUpdate.current = "automatic";
      setView("decisions");
    }
  }

  function clearSelection() {
    savedSelection.current = null;
    window.getSelection()?.removeAllRanges();
    setLocalError(null);
  }

  function addSelection() {
    const range = (source.current && selectedUnits(source.current)) ?? savedSelection.current;
    if (!range) {
      setLocalError("noSelection");
      return;
    }
    const [first, last] = range;
    const value = draft.text.slice(first, last);
    const start = offsets.bytes[first] - 1;
    const end = offsets.bytes[last] - 1;
    if (start < 0 || end <= start || value.trim() !== value
      || [...active, ...pending].some((item) => item.start < end && start < item.end)) {
      setLocalError("invalidSelection");
      return;
    }
    setAdded([...added, { start, end, category }]);
    clearSelection();
  }

  function toggleAutomatic(index: number, include: boolean) {
    const entity = draft.entities.find((item) => item.index === index)!;
    if (include && added.some((item) => item.start < entity.end && entity.start < item.end)) {
      setLocalError("invalidSelection");
      return;
    }
    setExcluded(include ? excluded.filter((item) => item !== index) : [...excluded, index]);
    if (!include) setSeparated(separated.filter((item) => item !== index));
    clearSelection();
  }

  function submit(direct: boolean) {
    if (direct && directDisabled) return;
    setLocalError(null);
    onApprove({ excluded, added, ...(separated.length > 0 && { separated }),
      ...(pending.length > 0 && { decisions: pending.map((_, i) => decisions[i] ?? { action: "automatic" }) }) }, direct);
  }

  function editIssue() {
    if (issueAdded >= 0) setAdded(added.filter((_, index) => index !== issueAdded));
    else if (issueAutomatic) toggleAutomatic(issueAutomatic.index, false);
    else if (issuePending) {
      const next = { ...decisions };
      delete next[issuePending.index];
      setDecisions(next);
      jumpTo(issuePending.index);
    }
    onResolveIssue();
  }

  function separateIssue() {
    if (issueAdded >= 0) setAdded(added.map((item, index) => index === issueAdded ? { ...item, separate: true } : item));
    else if (issueAutomatic && !separated.includes(issueAutomatic.index)) setSeparated([...separated, issueAutomatic.index]);
    onResolveIssue();
  }

  function renderSource() {
    let cursor = 0;
    const spans = [...active, ...unresolved].sort((a, b) => a.start - b.start);
    const highlights = spans.map((item) => {
      const start = offsets.units[item.start];
      const end = offsets.units[item.end];
      const before = draft.text.slice(cursor, start);
      cursor = end;
      return <Fragment key={item.start}>{before}<mark title={copy.categories[item.category]}>{draft.text.slice(start, end)}</mark></Fragment>;
    });
    return <pre ref={source} className="review-preview" aria-label={copy.source} tabIndex={0}
      onMouseUp={() => { savedSelection.current = selectedUnits(source.current!); }}
      onKeyUp={() => { savedSelection.current = selectedUnits(source.current!); }}>
      {highlights}{draft.text.slice(cursor)}
    </pre>;
  }

  const fallback = approved ? copy.retryExport : copy.retryPreview;
  const errorText = error == null ? null : language === "fr" ? messageFor(error, fallback, true)
    : englishReviewErrors[error as ServiceError] ?? fallback;

  const ocrGaps = draft.ocrReviewed
    ? [...draft.text.matchAll(/\[(?:PASSAGE ILLISIBLE NON TRANSCRIT|ZONE MANUSCRITE NON TRANSCRITE|PAGE NON TRANSCRITE(?: \/ PAGE NOT TRANSCRIBED)?)\]/g)].length : 0;

  return <main className={approved ? "review-workspace" : "review-workspace review-with-action"} aria-labelledby="review-title" lang={language}
    onDragOver={(event) => event.preventDefault()} onDrop={(event) => event.preventDefault()}>
    <header className="review-header">
      <div className="review-frame">
        <ol className="review-steps" aria-label={language === "fr" ? "Étapes du document" : "Document steps"}>
          <li>{language === "fr" ? "01  Importer" : "01  Import"}</li>
          <li aria-current={approved ? undefined : "step"}>{language === "fr" ? "02  Vérifier" : "02  Review"}</li>
          <li aria-current={approved ? "step" : undefined}>{language === "fr" ? "03  Exporter" : "03  Export"}</li>
        </ol>
        <div className="review-title-row">
          <div className="review-doc-heading">
            <FileText size={23} aria-hidden="true" />
            <div><h1 ref={title} tabIndex={-1} id="review-title">{approved ? (previewRequested ? copy.preview : copy.readyToExport) : copy.review}</h1>
              <p>{context && <>{context}<span aria-hidden="true"> / </span></>}{draft.filename}</p>
              {draft.format === "pdf" && <p>{draft.ocrReviewed ? copy.ocrLayout : copy.pdfLayout}</p>}
              {ocrGaps > 0 && <p role="status">{language === "fr"
                ? `Zones ou pages non transcrites signalées dans le texte : ${ocrGaps}.`
                : `Untranscribed regions or pages marked in the text: ${ocrGaps}.`}</p>}
              {draft.format === "pdf" && !!draft.wrappedTablePages?.length &&
                <p>{copy.pdfWrap} {draft.wrappedTablePages.join(", ")}.</p>}
            </div>
          </div>
          <label className="review-language"><span className="sr-only">{copy.language}</span>
            <select value={language} onChange={(event) => onLanguage(event.target.value as ReviewLanguage)}>
              <option value="fr">Français</option><option value="en">English</option>
            </select>
          </label>
        </div>
        <div className="review-summary">
          <div className="review-counts" role="status">
            <span>{approved ? copy.confirmed(approved.substitutions) : copy.proposed(active.length + unresolved.length)}</span>
            {approved?.automaticMasks !== undefined ? <span>{copy.automaticMasks(approved.automaticMasks)}</span> : null}
            <span className={!approved && unresolved.length > 0 ? "review-count-pending" : "review-decided"}>
              {copy.remaining(approved ? 0 : unresolved.length)}
            </span>
            {approved && <span>{copy.allResolved}</span>}
          </div>
          {!approved && <nav aria-label={copy.review} className="review-tabs">
            <button type="button" aria-pressed={view === "decisions"} onClick={() => { setView("decisions"); clearSelection(); }}>{copy.decisions}</button>
            <button type="button" aria-pressed={view === "text"} onClick={() => { setView("text"); clearSelection(); }}>{copy.original}</button>
            {groups.length > 0 && <button type="button" onClick={showAutomatic}>{copy.autoShortcut}</button>}
          </nav>}
        </div>
      </div>
    </header>

    {!approved && <div className="review-action-bar">
      <div className="review-frame">
        <p role="status">{unresolved.length > 0 ? copy.reviewProgress(occurrences.length - unresolved.length, occurrences.length)
          : active.length > 0 ? (occurrences.length > 0 ? copy.allResolved : copy.noDecisions)
            : copy.needSubstitution}</p>
        {unresolved.length > 0 && <p>{copy.automaticPending}</p>}
        <div className="review-controls">
          <button ref={previewButton} className="button" type="button" disabled={previewDisabled} onClick={() => submit(false)}>
            {copy.preview}
          </button>
          <button ref={directButton} className="button primary review-preview-action" type="button"
            disabled={directDisabled} onClick={() => submit(true)}>
            {draft.ocrReviewed ? copy.exportMarkdown : copy.export}<ArrowRight size={17} aria-hidden="true" />
          </button>
        </div>
      </div>
    </div>}

    <div className="review-scroll" ref={body}>
      <div className="review-frame review-content">
        {!approved && <p className="review-local-note">
          {language === "fr"
            ? "Sur les documents synthétiques, comparez les substitutions au texte original. Des passages peuvent ne pas avoir été repérés."
            : "On synthetic documents, compare the proposed substitutions with the original text. Some passages may not have been detected."}
        </p>}
        {approved ? <>
          <form id="review-export" className="review-export" onSubmit={(event) => { event.preventDefault(); onExport(); }}>
            {draft.ocrReviewed && <label>{copy.exportFormat}<select disabled={busy} value={markdownOutput ? "md" : pdfOutput ? "pdf" : "txt"}
              onChange={(event) => {
                const stem = filename.trim().replace(/\.(?:md|pdf|txt)$/i, "");
                onFilename(`${stem}.${event.currentTarget.value}`);
              }}>
              <option value="pdf">{copy.textPdf}</option><option value="md">Markdown (.md)</option><option value="txt">TXT</option>
            </select></label>}
            <p><strong>{copy.filename}</strong> <bdi>{filename}</bdi></p>
            <p>{copy.destination}</p>
            {markdownOutput && <p>{language === "fr"
              ? "Seuls les tableaux dont les cellules ont pu être vérifiées sont structurés. Le reste est conservé en texte."
              : "Only tables whose cells could be verified are structured. Other content is kept as text."}</p>}
          </form>
          <details className="review-disclosure" open={previewRequested}>
            <summary>{copy.preview}</summary>
            <p className="review-privacy"><ShieldAlert size={19} aria-hidden="true" />{copy.verifyPrivacy}</p>
            <pre className="review-preview" aria-label={copy.output} tabIndex={0}>{approved.text}</pre>
          </details>
        </> : view === "text" ? <>
          <p>{copy.inspectSource}</p>
          <div className="review-add">
            <label>{copy.selectCategory} <select value={category} disabled={busy}
              onChange={(event) => setCategory(event.target.value as ManualSpan["category"])}>
              {Object.entries(copy.categories).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
            </select></label>
            <button type="button" className="button" disabled={busy}
              onMouseDown={(event) => event.preventDefault()} onClick={addSelection}>{copy.add}</button>
          </div>
          {renderSource()}
        </> : <>
          {current ? <>
            <div ref={cardAnchor} className="review-navigator">
              <label>{copy.jump}
                <select value={current.index} disabled={busy} onChange={(event) => jumpTo(Number(event.target.value))}>
                  {occurrences.map((item) => <option key={item.index} value={item.index}>
                    {location(copy, item.line, item.page)} · {item.value}{decisions[item.index] ? ` · ${copy.resolved}` : ""}
                  </option>)}
                </select>
              </label>
              <div className="review-controls">
                <button type="button" className="button" disabled={busy || position <= 0}
                  onClick={() => go(-1)}><ArrowUp size={16} aria-hidden="true" />{copy.previous}</button>
                <button type="button" className="button" disabled={busy || position >= occurrences.length - 1}
                  onClick={() => go(1)}>{copy.next}<ArrowDown size={16} aria-hidden="true" /></button>
              </div>
            </div>
            <DecisionCard key={current.index} item={current} choices={compatible} decision={decisions[current.index]}
              text={draft.text} units={offsets.units} copy={copy} busy={busy}
              identifierCopies={sameIdentifier.length + 1} heading={decisionHeading}
              onChoose={(decision) => {
                const next = { ...decisions, [current.index]: decision };
                for (const item of sameIdentifier) next[item.index] = decision;
                resolve(next);
              }}
              onLinkAll={(id) => {
                const next = { ...decisions };
                for (const item of [current, ...compatible]) {
                  next[item.index] = { action: "link", candidate: item.candidates.findIndex((candidate) => candidate.id === id) };
                }
                resolve(next);
              }} />
          </> : null}
          {groups.length > 0 && <AutomaticList groups={groups} draft={draft} excluded={omitted} separated={separated}
            offsets={offsets.units} lines={lines} copy={copy} busy={busy} onToggle={toggleAutomatic} disclosure={automaticList} />}
          {added.length > 0 && <section className="review-card" aria-label={copy.manual}><h2>{copy.manual}</h2>
            <ul className="review-occurrences">
              {added.map((item, i) => <li key={item.start}>
                {draft.pageStarts && <small>{copy.page(locateLine(draft.pageStarts, item.start))}</small>}
                <Excerpt text={draft.text} start={offsets.units[item.start]} end={offsets.units[item.end]} />
                <button type="button" className="button" disabled={busy}
                  onClick={() => { setAdded(added.filter((_, index) => index !== i)); setLocalError(null); }}>
                  {copy.removeAdded}
                </button>
              </li>)}
            </ul>
          </section>}
        </>}
      </div>
    </div>

    <footer className="review-footer">
      <div className="review-frame">
        <ReviewError text={localError ? copy[localError] : errorText} />
        {busy && <p className="review-meta" role="status">{exporting ? copy.exporting : copy.checking}</p>}
        {exportCancelled && <p className="review-meta" role="status">{copy.exportCancelled}</p>}
        {showIssue && <div className="feedback error" role="alert">
          <p>{conflict.issue === "reversal" ? copy.reversalConflict : copy.changedConflict}</p>
          {draft.pageStarts && <small>{copy.page(locateLine(draft.pageStarts, range.start))}</small>}
          <Excerpt text={draft.text} start={offsets.units[range.start]} end={offsets.units[range.end]} />
          {!issuePending && conflict.issue === "reversal" && <p>{copy.keepWarning}</p>}
          <div className="review-controls">
            {canSeparate && <button type="button" className="button" disabled={busy} onClick={separateIssue}>{copy.separate}</button>}
            <button type="button" className="button" disabled={busy} onClick={editIssue}>
              {issueAdded >= 0 ? copy.removeConflict : issuePending ? copy.jump : copy.keep}
            </button>
          </div>
        </div>}
        <div className="review-footer-actions">
          <div className="review-controls">
            <button type="button" className="button" disabled={busy} onClick={onClose}>{copy.cancel}</button>
            {approved && <button type="button" className="button" disabled={busy} onClick={onBack}>
              <ArrowLeft size={17} aria-hidden="true" />{copy.back}
            </button>}
          </div>
          <div className="review-controls">
            <p className="review-meta">{copy.experimental}</p>
            {approved ? <button key="export" className="button primary" type="submit" form="review-export" disabled={busy || !filename.trim()}>
              {exporting ? copy.exporting : markdownOutput
                ? copy.exportMarkdown : pdfOutput ? copy.exportPdf : copy.export}
            </button> : null}
          </div>
        </div>
      </div>
    </footer>
  </main>;
}
