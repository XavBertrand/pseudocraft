import type { LexicalChoice } from "../types/workspace";
import type { FrontendGroupProjection } from "../types/workspace";
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type RefObject } from "react";
import { ArrowLeft, ArrowRight, Check, FileText, ShieldAlert } from "lucide-react";
import { englishReviewErrors, reviewStrings, type ReviewLanguage } from "./reviewStrings";
import { eligibleReviewEffort } from "./reviewEffort";
import { groupEligibility, diagnosticGroupProjection, type GroupKind, type UiGroupBlock } from "./groupEligibility";
import { ReviewSplit } from "./ReviewSplit";
import { NamesMap } from "./NamesMap";
import { ValueSections, type ValueQuestion } from "./ValueSections";
import { IdentityMap, identityColor, targetKey, type MapAlias, type MapRow } from "./IdentityMap";
import { messageFor } from "../lib/backend";
import { useReviewAssistance } from "../hooks/useReviewAssistance";
import type {
  ApprovedReview, CanonicalLabel, ConfirmedGroupLink, GroupedReview, ManualSpan, MergedReviewMention, MappingEdit, MappingTarget, PendingOccurrence, PreparedReview, ReviewConflict, ReviewDecision, ReviewDraft, ReviewEdits, ReviewPreparation, ServiceError, SuggestedReviewAlias, CaseSelection, ReviewAssistance, NameAction, NameDecisionResult,
} from "../types/workspace";

type Range = Pick<ManualSpan, "start" | "end">;
type Copy = typeof reviewStrings[ReviewLanguage];
type Occurrence = PendingOccurrence & { index: number; line: number; page?: number; value: string };
const preservesSource = (decision?: ReviewDecision) => decision?.action === "keep" || decision?.action === "exclude_false_positive";
type MapSnapshot = {
  lexicalChoices: LexicalChoice[];
  excluded: number[]; added: ReviewEdits["added"]; separated: number[];
  decisions: Record<number, ReviewDecision>; mapping: MappingEdit[]; iterationProofs: MappingEdit[];
  reclassified: ManualSpan[]; merged: MergedReviewMention[]; canonicalLabels: CanonicalLabel[];
  unassigned: Range[];
};
function spanKey(span: Range) { return `${span.start}:${span.end}`; }
function sameDraftTarget(a: MappingTarget, b: MappingTarget) {
  if (a.kind === "existing" || b.kind === "existing" || a.kind !== b.kind || spanKey(a.anchor) !== spanKey(b.anchor)) return false;
  return a.kind === "new" || (b.kind === "replacement" && a.generation === b.generation && a.alias === b.alias);
}
function groupable(category: ManualSpan["category"]) {
  return category === "person" || category === "organization" || category === "location";
}
function editableCategory(category: ManualSpan["category"]) {
  return groupable(category) || category === "address";
}
function searchableLabel(text: string) {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}
function mapReanchor(edits: MappingEdit[]) {
  const anchors = new Map<string, Range>();
  for (const edit of edits) {
    if (edit.target.kind === "existing") continue;
    const key = targetKey(edit.target);
    if (!anchors.has(key) || spanKey(edit.span) === spanKey(edit.target.anchor)) anchors.set(key, edit.span);
  }
  return edits.map(edit => edit.target.kind !== "existing"
    ? { ...edit, target: { ...edit.target, anchor: anchors.get(targetKey(edit.target))! } } : edit);
}

const priority = { identity_conflict: 0, ambiguous_identity: 1, identifier: 2 };

function parseAssistanceBudget(input: string) {
  if (!input) return undefined;
  const budget = Number(input);
  return Number.isInteger(budget) && budget >= 1 && budget <= 4096 ? budget : null;
}

function AssistanceBudget({ label, all, value, onChange }: {
  label: string; all: string; value: string; onChange(value: string): void;
}) {
  return <label>{label} <input type="number" min={1} max={4096} step={1} value={value}
    placeholder={all} onChange={event => onChange(event.currentTarget.value)} /></label>;
}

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
  if (current.candidates.length !== 1 || !current.candidates[0].compatible
    || current.candidates[0].individualOnly) return [];
  return occurrences.filter((item) =>
    item.index !== current.index && !decisions[item.index] && item.reason === current.reason
      && item.category === current.category && item.value === current.value
      && item.candidates.length === current.candidates.length
      && item.candidates.every((candidate, i) => candidate.compatible && !candidate.individualOnly && candidate.id === current.candidates[i].id));
}

function ReviewError({ text }: { text: string | null }) {
  return text && <p className="feedback error" role="alert">{text}</p>;
}

function DecisionCard({ item, choices, decision, text, units, copy, busy, identifierCopies, heading, onChoose, onLinkAll, competingHint, incompatibleHint }: {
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
  competingHint: string;
  incompatibleHint: string;
}) {
  const isIdentifier = item.reason === "identifier";
  const reason = isIdentifier ? copy.identifier : item.reason === "identity_conflict" ? copy.conflict : copy.ambiguous;
  return <section className="review-card" id="review-inline-decision" aria-labelledby="review-decision-heading">
    <div className="review-card-meta">
      <span>{reason} · {copy.categories[item.category]} · {location(copy, item.line, item.page)}</span>
      {decision && <span className="review-decided"><Check size={15} aria-hidden="true" />{copy.resolved}</span>}
    </div>
    <h2 ref={heading} id="review-decision-heading" tabIndex={-1}>{isIdentifier ? copy.replaceQuestion : copy.who}</h2>
    <Excerpt text={text} start={units[item.start]} end={units[item.end]} />
    {identifierCopies > 1 && <p>{copy.identifierCopies(identifierCopies)}</p>}
    {item.candidates.filter(candidate => candidate.compatible).length > 1 && <p>{competingHint}</p>}
    <div className="review-candidates">
      {item.candidates.map((candidate, index) => <button key={candidate.id} type="button" className="review-choice"
        aria-pressed={decision?.action === "link" && decision.candidate === index} disabled={busy || !candidate.compatible}
        onClick={() => onChoose({ action: "link", candidate: index })}>
        <strong>{copy.link(candidate.original)}</strong>
        <span>{copy.pseudonym(candidate.pseudonym)}</span>
        {candidate.saved && <small>{copy.saved}</small>}
        {!candidate.compatible && <small>{incompatibleHint}</small>}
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
    {item.canKeepInClear !== false && <div className="review-disclosure">
      <p className="review-privacy" id="review-keep-warning">
        <ShieldAlert size={18} aria-hidden="true" />{copy.keepWarning}
      </p>
      {decision?.action !== "keep" && <button type="button" className="button" disabled={busy}
        aria-describedby="review-keep-warning" onClick={() => onChoose({ action: "keep" })}>
        {copy.keepClear}
      </button>}
    </div>}
  </section>;
}

export function ReviewWorkspace({ draft, approved, filename, busy: workBusy, exporting, previewRequested, error, conflict: approvalConflict, context, sourceRaster,
  exportCancelled, language, onLanguage, onClose, onApprove, onPrepare, onBack, onFilename, onExport, onResolveIssue, onSaveDiagnostic, onSuggestAlias, onSuggestGroupAlias, onConfirmCandidateGroup, onConfirmDraftIdentityGroup, onDecideNames, assistance, assistanceSelection, augmentationEnabled, validatorEnabled,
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
  sourceRaster?: { image: string; page: number } | null;
  language: ReviewLanguage;
  onLanguage(language: ReviewLanguage): void;
  onClose(): void;
  onApprove(edits: ReviewEdits, direct: boolean, stamp?: string): void | Promise<PreparedReview | undefined>;
  onPrepare?(edits: ReviewEdits): Promise<ReviewPreparation>;
  /** Sends every name decision in one call and resolves with the whole new review. */
  onDecideNames?(nameDecisions: NameAction[], decisions: (ReviewDecision | { action: "automatic" })[]): Promise<NameDecisionResult>;
  assistance?: ReviewAssistance;
  assistanceSelection?: CaseSelection;
  augmentationEnabled?: boolean;
  validatorEnabled?: boolean;
  onSuggestAlias?(span: Range, category: ManualSpan["category"], aliases: string[]): Promise<SuggestedReviewAlias>;
  onSaveDiagnostic?(advanced?: boolean, clientProjection?: FrontendGroupProjection): Promise<boolean>;
  onSuggestGroupAlias?(groupId: number, spans: Range[], detached: boolean, currentAliases: string[], expectedAlias?: string): Promise<SuggestedReviewAlias>;
  onConfirmCandidateGroup?(groupId: number, spans: Range[], edits: ReviewEdits): Promise<ConfirmedGroupLink[]>;
  onConfirmDraftIdentityGroup?(groupId: number, spans: Range[], edits: ReviewEdits): Promise<MappingEdit[]>;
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
  const suggestActive = useRef(false);
  const [suggesting, setSuggesting] = useState(false);
  const [groupNotice, setGroupNotice] = useState<{ applied: number; left: number } | null>(null);
  const [groupConfirm, setGroupConfirm] = useState<{ category: ManualSpan["category"]; kind: "propose" | "keep" } | null>(null);
  const [namesBusy, setNamesBusy] = useState(false);
  const [droppedDecisions, setDroppedDecisions] = useState(0);
  const [namesError, setNamesError] = useState<string | null>(null);
  const [namesErrorFrom, setNamesErrorFrom] = useState<"names" | "values">("names");
  const busy = workBusy || suggesting || namesBusy;
  const [aliasSpellings, setAliasSpellings] = useState<Record<string, string>>({});
  const [aliasError, setAliasError] = useState<string | null>(null);
  const [diagnosticState, setDiagnosticState] = useState<"saving" | "saved" | "failed">();
  const diagnosticDialog = useRef<HTMLDialogElement>(null);
  const diagnosticSaving = useRef(false);
  async function saveDiagnostic(advanced: boolean) {
    if (!onSaveDiagnostic || busy || diagnosticSaving.current) return;
    diagnosticSaving.current = true;
    setDiagnosticState("saving");
    try {
      const saved = await (advanced ? onSaveDiagnostic(true)
        : onSaveDiagnostic(false, diagnosticGroupProjection(groupAssessment, !approved, effort?.workload)));
      setDiagnosticState(saved ? "saved" : undefined);
    } catch {
      setDiagnosticState("failed");
    } finally {
      diagnosticSaving.current = false;
    }
  }

  const augmentation = useReviewAssistance(assistance, assistanceSelection, draft.token, "augmentation",
    !approved && Boolean(augmentationEnabled), true);
  const localAdvice = useReviewAssistance(assistance, assistanceSelection, draft.token, "validator",
    !approved && Boolean(validatorEnabled));
  const [focusedSuggestion, setFocusedSuggestion] = useState<ManualSpan>();
  const [previewedSuggestion, setPreviewedSuggestion] = useState<ManualSpan>();
  const [scanBudget, setScanBudget] = useState("");
  const [validatorBudget, setValidatorBudget] = useState("");
  const savedSuggestion = useRef<Range | null>(null);
  const suggestionForm = useRef<HTMLFormElement>(null);
  const source = useRef<HTMLPreElement>(null);
  const savedSelection = useRef<readonly [number, number] | null>(null);
  const [expandedPane, setExpandedPane] = useState<"source" | "map" | null>(null);
  const [showRaster, setShowRaster] = useState(false);
  const [sourceChoice, setSourceChoice] = useState<{ left: number; top: number; above: boolean } | null>(null);
  const [sourceTarget, setSourceTarget] = useState("new");
  const [sourceAlias, setSourceAlias] = useState("");
  const [sourceSearch, setSourceSearch] = useState("");
  const [focusedMention, setFocusedMention] = useState<string>();
  const [sourceReveal, setSourceReveal] = useState<{ key: string }>();
  const [pickedMentions, setPickedMentions] = useState<Set<string>>(new Set());
  const documentScroll = useRef<HTMLDivElement>(null);
  const [excluded, setExcluded] = useState<number[]>(() => draft.historicalEdits?.excluded ?? []);
  const [added, setAdded] = useState<ReviewEdits["added"]>(() => draft.historicalEdits?.added ?? []);
  const [separated, setSeparated] = useState<number[]>(() => draft.historicalEdits?.separated ?? []);
  const hybridReview = draft.lexicalScopes !== undefined;
  const namesReview = draft.names !== undefined;
  const shownToken = useRef(draft.token);
  shownToken.current = draft.token;
  /** Hybrid and names reviews answer each question where it stands: no identity-map actions. */
  const localReview = hybridReview || namesReview;
  const lexicalScopes = draft.lexicalScopes ?? [];
  const lexicalAutomatic = draft.lexicalAutomatic ?? 0;
  const [lexicalChoices, setLexicalChoices] = useState<LexicalChoice[]>(() => draft.historicalEdits?.lexicalChoices ?? []);
  const [iterationProofs, setIterationProofs] = useState<MappingEdit[]>(() => draft.historicalEdits?.iterationProofs ?? []);
  const [explicitDecisions, setDecisions] = useState<Record<number, ReviewDecision>>(() => {
    const proved = new Set((draft.historicalEdits?.iterationProofs ?? []).map(edit => spanKey(edit.span)));
    return Object.fromEntries((draft.historicalEdits?.decisions ?? []).flatMap((decision, index) => {
      const row = draft.identifierReviews?.[index];
      return decision && (!row || !proved.has(spanKey(row))) ? [[index, decision]] : [];
    }));
  });
  const [mapping, setMapping] = useState<MappingEdit[]>(() => draft.historicalEdits?.mapping ?? []);
  const [reclassified, setReclassified] = useState<ManualSpan[]>(() => draft.historicalEdits?.reclassified ?? []);
  const [merged, setMerged] = useState<MergedReviewMention[]>(() => draft.historicalEdits?.merged ?? []);
  const [canonicalLabels, setCanonicalLabels] = useState<CanonicalLabel[]>(() => draft.historicalEdits?.canonical_labels ?? []);
  const [unassigned, setUnassigned] = useState<Range[]>([]);
  const unassignedKeys = useMemo(() => new Set(unassigned.map(spanKey)), [unassigned]);
  const [showSuggestions, setShowSuggestions] = useState(false);
  const [past, setPast] = useState<MapSnapshot[]>([]);
  const [future, setFuture] = useState<MapSnapshot[]>([]);
  const [index, setIndex] = useState<number>();
  const [category, setCategory] = useState<ManualSpan["category"]>("person");
  const [localError, setLocalError] = useState<"noSelection" | "invalidSelection" | null>(null);
  const offsets = useMemo(() => positions(draft.text), [draft.text]);
  const lines = useMemo(() => [0, ...Array.from(draft.text.matchAll(/\n/g), ({ index }) => index + 1)], [draft.text]);
  const provedKeys = useMemo(() => new Set(iterationProofs.map(edit => spanKey(edit.span))), [iterationProofs]);
  const decisions = useMemo(() => {
    if (!iterationProofs.length) return explicitDecisions;
    const projected = { ...explicitDecisions };
    draft.identifierReviews?.forEach((item, index) => {
      if (provedKeys.has(spanKey(item))) projected[index] = { action: "separate" };
    });
    return projected;
  }, [explicitDecisions, draft.identifierReviews, iterationProofs, provedKeys]);
  const pending = draft.identifierReviews ?? [];
  const occurrences = useMemo(() => (draft.identifierReviews ?? []).map((item, index) => ({
    ...item, index, line: locateLine(lines, offsets.units[item.start]),
    page: draft.pageStarts ? locateLine(draft.pageStarts, item.start) : undefined,
    value: draft.text.slice(offsets.units[item.start], offsets.units[item.end]),
  })).sort((a, b) => priority[a.reason] - priority[b.reason] || a.start - b.start),
  [draft.identifierReviews, draft.pageStarts, draft.text, lines, offsets]);
  const unresolved = occurrences.filter((item) => !decisions[item.index]);
  const neutralEligible = unresolved.filter(item => item.canMaskAmbiguousPerson === true);
  const current = occurrences.find((item) => item.index === index);
  const compatible = current ? matchingPassages(current, occurrences, decisions) : [];
  const reviewLocalChoices = Boolean(current && (localReview || current.candidates.length > 1
    || current.candidates.some(candidate => candidate.individualOnly)));
  const group = current ? identifierGroup(current) : null;
  const sameIdentifier = !current || group === null ? [] : occurrences.filter((item) =>
    item.index !== current.index && item.category === current.category && identifierGroup(item) === group);
  const omitted = new Set(excluded);
  const structural = useMemo(() => ({
    replaced: new Set(merged.flatMap(item => item.fragments.map(spanKey))),
    types: new Map(reclassified.map(item => [spanKey(item), item.category])),
  }), [reclassified, merged]);
  const automatic = draft.entities.filter(item => !omitted.has(item.index) && !structural.replaced.has(spanKey(item)));
  const active = [...automatic, ...pending.filter((_, i) => decisions[i] && !preservesSource(decisions[i])),
    ...added.filter(item => !structural.replaced.has(spanKey(item))), ...merged];
  const edits = useMemo<ReviewEdits>(() => {
    const activeKeys = new Set([
      ...draft.entities.filter(item => !excluded.includes(item.index) && !structural.replaced.has(spanKey(item))),
      ...(draft.identifierReviews ?? []).filter((_, i) => decisions[i] && !preservesSource(decisions[i])),
      ...added.filter(item => !structural.replaced.has(spanKey(item))), ...merged,
    ].map(spanKey));
    const retained = mapReanchor(mapping.filter(edit => activeKeys.has(spanKey(edit.span))));
    const originalTargets = new Set(draft.entities.filter(item => activeKeys.has(spanKey(item))
      && !structural.types.has(spanKey(item)) && !unassignedKeys.has(spanKey(item)) && item.group !== undefined)
      .map(item => item.group));
    for (const edit of retained) if (edit.target.kind === "existing") originalTargets.add(edit.target.group);
    const labels = canonicalLabels.flatMap(entry => {
      if (entry.target.kind === "existing") return originalTargets.has(entry.target.group) ? [entry] : [];
      const before = mapping.find(edit => targetKey(edit.target) === targetKey(entry.target) && activeKeys.has(spanKey(edit.span)));
      const after = before && retained.find(edit => spanKey(edit.span) === spanKey(before.span));
      return after ? [{ ...entry, target: after.target }] : [];
    });
    return { excluded, added, ...(lexicalChoices.length > 0 && { lexicalChoices }), ...(separated.length > 0 && { separated }),
      ...(reclassified.length > 0 && { reclassified }),
      ...(merged.length > 0 && { merged }),
      ...(labels.length > 0 && { canonical_labels: labels }),
      ...(retained.length > 0 && { mapping: retained }),
      ...(iterationProofs.length > 0 && { iterationProofs }),
      ...(unassigned.length > 0 && { unassigned }),
      ...((draft.identifierReviews?.length ?? 0) > 0 && {
        decisions: draft.identifierReviews!.map((_, i) => decisions[i] ?? { action: "automatic" }),
      }),
      ...((draft.nameDecisions?.length ?? 0) > 0 && { nameDecisions: draft.nameDecisions }) };
  }, [draft.nameDecisions, draft.entities, draft.identifierReviews, excluded, added, separated, decisions, mapping, reclassified, merged, canonicalLabels, unassigned, unassignedKeys, structural, iterationProofs, lexicalChoices]);
  // The token is validated by Rust; this scope also detects edits made locally
  // while a proposal was awaiting its asynchronous reply.
  const proposalScope = useRef<{ token: string; edits: ReviewEdits; open: boolean } | null>(null);
  useLayoutEffect(() => {
    proposalScope.current = { token: draft.token, edits, open: !approved && !workBusy };
    return () => { proposalScope.current = null; };
  }, [draft.token, edits, approved, workBusy]);
  const [preparation, setPreparation] = useState<{
    edits: ReviewEdits; result?: ReviewPreparation; error?: unknown; dynamic?: boolean;
  }>();
  const [preparationRetry, setPreparationRetry] = useState(0);
  useEffect(() => {
    if (!onPrepare || approved || active.length + unresolved.length + lexicalScopes.length + lexicalAutomatic === 0) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    function fetchMap(attempt = 0) {
      timer = setTimeout(() => {
        void onPrepare!(edits).then(result => {
          if (!cancelled) setPreparation(previous => ({ edits, result, dynamic: previous?.dynamic
            || ("prepared" in result && result.prepared.groupedReview !== undefined) }));
        }, error => {
          if (cancelled) return;
          if (error === "busy" && attempt < 4) fetchMap(attempt + 1);
          else setPreparation(previous => ({ edits, error, dynamic: previous?.dynamic }));
        });
      }, attempt === 0 ? 100 : 150 * attempt);
    }
    fetchMap();
    return () => { cancelled = true; clearTimeout(timer); };
  }, [onPrepare, edits, approved, active.length, unresolved.length, lexicalScopes.length, lexicalAutomatic, preparationRetry]);
  const currentPreparation = preparation?.edits === edits ? preparation : undefined;
  const result = currentPreparation?.result;
  const prepared = result && "prepared" in result ? result.prepared : undefined;
  // Once Rust supplies proposals tied to the edited plan, the initial
  // hypotheses must not reappear while a new edit/undo is being checked.
  const usesDynamicProposals = Boolean(preparation?.dynamic || prepared?.groupedReview !== undefined);
  const rawGroups = prepared?.groupedReview ?? (usesDynamicProposals ? [] : draft.groupedReview ?? []);
  const conflict = approvalConflict ?? (result && "conflict" in result ? result : null);
  const preparationError = currentPreparation?.error;
  const emitted = new Map(prepared?.replacements.map(item => [spanKey(item), item]));
  const tr = (fr: string, en: string) => language === "fr" ? fr : en;
  const namesToConfirm = draft.names?.names.filter(entry => entry.status === "ask").length ?? 0;
  /** Answers still owed before a names review can be prepared at all. */
  const openAnswers = namesReview ? unresolved.length + namesToConfirm : 0;
  /** Manual edits of the identity map are not part of a names review: Rust refuses them at approval. */
  function namesRefuse() {
    if (!namesReview) return false;
    setAliasError(tr("Cette revue passe par la carte des noms : les ajouts et modifications manuels de la carte d’identités ne sont pas pris en charge.",
      "This review uses the name map: manual additions and edits of the identity map are not supported."));
    return true;
  }
  /** The protective answer the screen proposes for a question; every one is also offered one by one. */
  function proposal(item: Occurrence): ReviewDecision {
    if (item.reason === "identifier") return { action: "substitute" };
    return item.canMaskAmbiguousPerson === true ? { action: "mask_ambiguous_person" } : { action: "separate" };
  }
  const keepable = (item: Occurrence) => item.canKeepInClear !== false;
  const groupedQuestions: [ManualSpan["category"], Occurrence[]][] = [];
  if (namesReview) {
    const byCategory = new Map<ManualSpan["category"], Occurrence[]>();
    for (const item of unresolved) byCategory.set(item.category, [...(byCategory.get(item.category) ?? []), item]);
    for (const entry of byCategory) if (entry[1].length >= 2) groupedQuestions.push(entry);
  }
  /** One local update, hence one native check: nothing is answered across categories. */
  function answerGroup(category: ManualSpan["category"], kind: "propose" | "keep") {
    const open = unresolved.filter(item => item.category === category);
    const items = kind === "keep" ? open.filter(keepable) : open;
    if (busy || open.length < 2 || items.length === 0) return;
    // One history entry for the whole group: a single undo takes it back.
    saveMapEdit();
    const keys = new Set(items.map(item => spanKey(item)));
    setMapping(mapReanchor(mapping.filter(edit => !keys.has(spanKey(edit.span)))));
    setGroupNotice(items.length < open.length ? { applied: items.length, left: open.length - items.length } : null);
    const next = { ...explicitDecisions };
    for (const item of items) next[item.index] = kind === "keep" ? { action: "keep" } : proposal(item);
    setDecisions(next);
    setIndex(undefined);
    setGroupConfirm(null);
  }
  /** Questions about other information, as the grouped sections show them. */
  const valueQuestions: ValueQuestion[] = namesReview ? occurrences.map(item => ({
    index: item.index, category: item.category, start: item.start, end: item.end, canKeep: keepable(item),
    original: draft.text.slice(offsets.units[item.start], offsets.units[item.end]),
    answer: !decisions[item.index] ? undefined : decisions[item.index]!.action === "keep" ? "keep" : "replace",
  })) : [];
  /** One local update for every question of a line. */
  function answerQuestions(indices: number[], answer: "replace" | "keep" | null) {
    if (busy) return;
    const next = { ...explicitDecisions };
    for (const item of occurrences.filter(item => indices.includes(item.index))) {
      if (answer === null) delete next[item.index];
      else next[item.index] = answer === "keep" ? { action: "keep" } : proposal(item);
    }
    setDecisions(next);
    setIndex(undefined);
  }
  async function decideNames(nameDecisions: NameAction[], from: "names" | "values" = "names") {
    if (!onDecideNames || namesBusy) return;
    setNamesErrorFrom(from);
    const asked = draft.token;
    setNamesBusy(true);
    setNamesError(null);
    setAliasError(null);
    try {
      const result = await onDecideNames(nameDecisions,
        (draft.identifierReviews ?? []).map((_, i) => decisions[i] ?? { action: "automatic" as const }));
      // A reply about a review which is no longer shown is dropped.
      if (shownToken.current !== asked) return;
      // The reply is the whole truth: answers are replaced, never merged.
      setDecisions(Object.fromEntries(result.decisions.flatMap((decision, i) =>
        decision.action === "automatic" ? [] : [[i, decision as ReviewDecision]])));
      setDroppedDecisions(result.droppedDecisions);
      setIndex(undefined);
    } catch (error) {
      setNamesError(messageFor(error, tr("Cette décision n’a pas pu être appliquée.", "This decision could not be applied."), true, language));
    } finally {
      setNamesBusy(false);
    }
  }
  const mappingBySpan = useMemo(() => new Map([...mapping, ...iterationProofs].map(edit => [spanKey(edit.span), edit.target])), [mapping, iterationProofs]);
  const mapRows: MapRow[] = [];
  const mapAliases = new Map<string, MapAlias>();
  const originalColors = new Map(draft.entities.filter(item => item.group !== undefined)
    .map(item => [spanKey(item), item.group!]));

  function aliasKey(target: Extract<MappingTarget, {kind: "replacement"}>) {
    return [spanKey(target.anchor), target.generation, target.alias ?? ""].join(":");
  }
  function addMapRow(item: ManualSpan, status: MapRow["status"], originalTarget?: MappingTarget, proposal?: string | null) {
    const { start, end } = item;
    const key = spanKey(item);
    const category = structural.types.get(key) ?? item.category;
    const editable = editableCategory(item.category) && !("reason" in item) && !("fragments" in item)
      && !("mayExclude" in item && item.mayExclude === false)
      && (draft.entities.some(entity => spanKey(entity) === key) || added.some(entry => spanKey(entry) === key));
    const detached = status !== "excluded" && unassignedKeys.has(key);
    const target = status === "excluded" || detached ? undefined : mappingBySpan.get(key) ?? originalTarget;
    if (target && target.kind !== "existing" && groupable(category)) mapAliases.set(targetKey(target), {
      target, category, ...(onPrepare ? { original: textAt(target.anchor) } : {}), colorIndex: originalColors.get(spanKey(target.anchor)),
      label: onPrepare
        ? (target.kind === "replacement" && target.alias || emitted.get(spanKey(target.anchor))?.replacement || tr("Identité à finaliser", "Identity not final"))
        : target.kind === "replacement"
        ? (aliasSpellings[aliasKey(target)] ?? target.alias ?? (language === "fr" ? "Nouveau pseudonyme à l’export" : "New pseudonym at export"))
        : (language === "fr" ? `Nouvelle identité · ${textAt(target.anchor)}` : `New identity · ${textAt(target.anchor)}`),
    });
    const actual = emitted.get(key);
    const needsDecision = status === "pending";
    const awaitingGuard = Boolean(onPrepare && "reason" in item && status === "confirmed" && !prepared);
    // A names review prepares nothing until every question is answered: a row
    // without a replacement is then waiting, not failing.
    const awaitingAnswers = Boolean(onPrepare && openAnswers > 0 && !actual && !needsDecision
      && !detached && status !== "excluded");
    const exportState = status === "excluded" ? "excluded" : detached ? "unavailable"
      : needsDecision || awaitingGuard || awaitingAnswers ? "pending"
      : actual || !onPrepare && (proposal || target || status === "automatic") ? "active" : "unavailable";
    mapRows.push({ key, span: { start, end }, category, target, unassigned: detached,
      status: target && mappingBySpan.has(key) ? "confirmed" : status,
      // A names review takes only standard answers and name actions: no row offers
      // an identity attachment, reclassification, merge, exclusion or removal.
      canLink: !namesReview && groupable(category) && status !== "excluded"
        && !(status === "pending" && "reason" in item && item.reason === "identifier"),
      mergedFragments: "fragments" in item,
      canMergeFragments: !namesReview && editable && status !== "excluded" && category === "person",
      canReclassify: !namesReview && editable && status !== "excluded",
      canExclude: !namesReview && status === "automatic" && draft.entities.some(entity => spanKey(entity) === key && entity.mayExclude !== false),
      canRestore: !namesReview && status === "excluded" && (draft.entities.some(entity => spanKey(entity) === key)
        || occurrences.some(review => spanKey(review) === key && decisions[review.index]?.action === "exclude_false_positive")),
      canRemove: !namesReview && (added.some(entry => spanKey(entry) === key) || "fragments" in item),
      decision: "reason" in item,
      canMaskPending: "reason" in item && (item as PendingOccurrence).canMaskAmbiguousPerson === true,
      canExcludePending: "reason" in item && (item as PendingOccurrence).canExcludeAsFalsePositive === true,
      canReclassifyPending: "reason" in item && (item as PendingOccurrence).canReclassifyIdentity === true,
      ...(onPrepare ? {
        exportState, awaiting: awaitingAnswers, replacement: detached ? undefined : actual?.replacement,
        replacementReason: detached ? undefined : needsDecision
          ? tr("Une décision est nécessaire pour finaliser ce remplacement.", "A decision is required to finalize this replacement.")
          : awaitingAnswers
            ? openAnswers > 1 ? tr(`Remplacement calculé après les ${openAnswers} réponses restantes`,
              `Replacement computed after the ${openAnswers} remaining answers`)
              : tr("Remplacement calculé après la réponse restante", "Replacement computed after the remaining answer")
          : awaitingGuard
            ? tr("Vérification de l’association en cours.", "Checking this assignment.")
          : !actual && status !== "excluded" && (preparationError != null || conflict)
            ? tr("Préparation refusée : voir l’alerte.", "Preparation refused: see the alert.")
          : !actual && status !== "excluded" ? (currentPreparation
            ? tr("Remplacement non vérifié : choisissez une action.", "Replacement not verified: choose an action.")
            : tr("Vérification du remplacement…", "Checking the replacement…")) : undefined,
      } : { replacement: proposal ?? undefined }),
      manual: "source" in item && item.source === "manual" || added.some(entry => spanKey(entry) === key),
      units: [offsets.units[start], offsets.units[end]], value: textAt(item),
      page: draft.pageStarts ? locateLine(draft.pageStarts, start) : undefined,
    });
  }
  function textAt(span: Range) {
    return draft.text.slice(offsets.units[span.start], offsets.units[span.end]);
  }
  if (!approved) {
    for (const item of draft.entities) {
      if (omitted.has(item.index) || structural.replaced.has(spanKey(item)) || structural.types.has(spanKey(item))) continue;
      if (item.group === undefined || !item.pseudonym || !groupable(item.category)) continue;
      const target = { kind: "existing" as const, group: item.group };
      const original = textAt(item);
      const current = mapAliases.get(targetKey(target));
      if (!current || (onPrepare && original.length > (current.original?.length ?? 0))) {
        mapAliases.set(targetKey(target), { target, label: item.canonicalPseudonym ?? item.pseudonym, category: item.category,
          ...(onPrepare ? { original } : {}) });
      }
    }
    for (const item of occurrences) {
      const category = item.category;
      if (groupable(category)) {
        for (const candidate of item.candidates) {
          const target = { kind: "existing" as const, group: candidate.id };
          mapAliases.set(targetKey(target), { target, label: candidate.pseudonym, category,
            ...(onPrepare ? { original: candidate.original } : {}) });
        }
      }
      const decision = decisions[item.index];
      const candidate = decision?.action === "link" ? item.candidates[decision.candidate] : undefined;
      const displayed = decision?.action === "reclassify_identity" ? { ...item, category: decision.category } : item;
      addMapRow(displayed, preservesSource(decision) ? "excluded" : decision ? "confirmed" : "pending",
        candidate ? { kind: "existing", group: candidate.id } : undefined);
    }
    for (const item of draft.entities.filter(item => !structural.replaced.has(spanKey(item)))) addMapRow(item,
      omitted.has(item.index) ? "excluded" : "automatic",
      !groupable(item.category) || item.group === undefined || !item.pseudonym || separated.includes(item.index) || structural.types.has(spanKey(item))
        ? undefined : { kind: "existing", group: item.group },
      !groupable(item.category) && !separated.includes(item.index) ? item.pseudonym : undefined);
    for (const item of [...added.filter(item => !structural.replaced.has(spanKey(item))), ...merged]) addMapRow(item,
      !groupable(structural.types.get(spanKey(item)) ?? item.category) || mappingBySpan.has(spanKey(item)) ? "confirmed" : "pending");
    for (const { target, label } of canonicalLabels) {
      const current = mapAliases.get(targetKey(target));
      if (current) mapAliases.set(targetKey(target), { ...current, original: label });
    }
    const mentioned = new Set(mapRows.map(row => row.key));
    for (const item of prepared?.replacements ?? []) {
      if (!mentioned.has(spanKey(item))) addMapRow(item, "automatic");
    }
    mapRows.sort((a, b) => a.span.start - b.span.start);
  }
  function snapshot(): MapSnapshot {
    return { lexicalChoices, excluded, added, separated, decisions: explicitDecisions, mapping, iterationProofs, reclassified, merged, canonicalLabels, unassigned };
  }
  function saveMapEdit(keepIterationProofs = false) {
    setPast([...past.slice(-39), snapshot()]);
    setFuture([]);
    // Manual edits may invalidate anchor evidence. The proof-derived
    // "separate" entries are virtual; removing the proofs restores review
    // without modifying intentionally separate, linked or excluded rows.
    if (!keepIterationProofs && iterationProofs.length) setIterationProofs([]);
  }
  function openDecisions() {
    setExpandedPane(null);
    const next = unresolved[0] ?? occurrences[0];
    if (next) jumpTo(next.index);
  }
  function undoLast() {
    const state = past.at(-1);
    if (!state) return;
    setFuture([snapshot(), ...future]); setPast(past.slice(0, -1)); restoreMap(state);
  }
  /** A native error code, safe to read out: never a message or a value. */
  function preparationCode(error: unknown): string {
    const code = typeof error === "string" ? error
      : error !== null && typeof error === "object" ? Object.keys(error)[0] : undefined;
    return code !== undefined && /^[a-z0-9_]{1,64}$/.test(code) ? code : "unknown";
  }
  /** Always a sentence: a refused preparation is never shown with an empty reason. */
  function preparationText(code: unknown): string {
    if (code === "unmasked_critical") {
      return tr("Une donnée sensible ne peut pas rester en clair. Annulez la dernière action.",
        "A sensitive item cannot stay in clear. Undo the last action.");
    }
    const known = language === "fr" ? messageFor(code, "", true) : englishReviewErrors[code as ServiceError] ?? "";
    return known || tr("Cette combinaison de réponses n’a pas pu être vérifiée. Annulez la dernière action ou réessayez.",
      "This combination of answers could not be verified. Undo the last action or retry.");
  }
  function restoreMap(state: MapSnapshot) {
    setGroupNotice(null);
    setExcluded(state.excluded); setAdded(state.added); setSeparated(state.separated);
    setDecisions(state.decisions); setMapping(state.mapping); setIterationProofs(state.iterationProofs);
    setReclassified(state.reclassified); setMerged(state.merged); setCanonicalLabels(state.canonicalLabels);
    setUnassigned(state.unassigned);
    setLexicalChoices(state.lexicalChoices);
  }
  function updateLinks(rows: MapRow[], target: MappingTarget, preserveChoices = false) {
    if (namesRefuse()) return;
    if (busy) return;
    saveMapEdit();
    const keys = new Set(rows.map(row => row.key));
    setUnassigned(unassigned.filter(span => !keys.has(spanKey(span))));
    const next = { ...explicitDecisions };
    for (const item of occurrences) {
      if (!keys.has(spanKey(item)) || next[item.index]?.action === "reclassify_identity"
        || (preserveChoices && next[item.index]?.action === "link")) continue;
      const candidate = target.kind === "existing" ? item.candidates.findIndex(candidate => candidate.id === target.group) : -1;
      next[item.index] = item.reason === "identifier" ? { action: "substitute" }
        : candidate >= 0 ? { action: "link", candidate } : { action: "separate" };
    }
    setDecisions(next);
    if (current && keys.has(spanKey(current))) setIndex(undefined);
    setAliasError(null);
    setMapping(mapReanchor([
      ...mapping.filter(edit => !keys.has(spanKey(edit.span))),
      ...rows.map(row => ({ span: row.span, target })),
    ]));
  }
  function removeMapAlias(alias: MapAlias) {
    if (namesRefuse()) return;
    if (busy) return;
    const key = targetKey(alias.target);
    const rows = mapRows.filter(row => row.target && targetKey(row.target) === key && !provedKeys.has(row.key));
    if (rows.length === 0) return;
    const keys = new Set(rows.map(row => row.key));
    saveMapEdit();
    setUnassigned([...unassigned.filter(span => !keys.has(spanKey(span))), ...rows.map(row => row.span)]);
    setMapping(mapReanchor(mapping.filter(edit => !keys.has(spanKey(edit.span)))));
    setCanonicalLabels(canonicalLabels.filter(entry => targetKey(entry.target) !== key));
    const next = { ...explicitDecisions };
    for (const item of occurrences) if (keys.has(spanKey(item))) delete next[item.index];
    setDecisions(next);
    setIndex(undefined);
  }
  function maskAmbiguousPeople() {
    if (busy || neutralEligible.length === 0) return;
    saveMapEdit();
    const next = { ...explicitDecisions };
    const resolved = new Set(neutralEligible.map(spanKey));
    for (const item of neutralEligible) next[item.index] = { action: "mask_ambiguous_person" };
    setUnassigned(unassigned.filter(span => !resolved.has(spanKey(span))));
    setDecisions(next);
    if (current && resolved.has(spanKey(current))) setIndex(undefined);
  }
  function resolvePendingRows(rows: MapRow[], action: "mask" | "exclude") {
    if (busy || !rows.length) return;
    const requested = new Set(rows.map(row => row.key));
    const resolved = unresolved.filter(item => requested.has(spanKey(item)) && (action === "mask"
      ? item.canMaskAmbiguousPerson === true : item.canExcludeAsFalsePositive === true));
    if (!resolved.length || resolved.length !== requested.size) return;
    saveMapEdit();
    const next = { ...explicitDecisions };
    for (const item of resolved) next[item.index] = {
      action: action === "mask" ? "mask_ambiguous_person" : "exclude_false_positive",
    };
    setMapping(mapReanchor(mapping.filter(edit => !requested.has(spanKey(edit.span)))));
    setUnassigned(unassigned.filter(span => !requested.has(spanKey(span))));
    setDecisions(next);
    setIndex(undefined);
  }
  function reclassifyPendingRows(rows: MapRow[], category: "person" | "organization" | "location") {
    if (busy || !rows.length) return;
    const keys = new Set(rows.map(row => row.key));
    const resolved = unresolved.filter(item => keys.has(spanKey(item))
      && item.canReclassifyIdentity === true && item.category !== category);
    if (resolved.length !== keys.size) return;
    saveMapEdit();
    const next = { ...explicitDecisions };
    for (const item of resolved) next[item.index] = { action: "reclassify_identity", category };
    setMapping(mapReanchor(mapping.filter(edit => !keys.has(spanKey(edit.span)))));
    setUnassigned(unassigned.filter(span => !keys.has(spanKey(span))));
    setDecisions(next);
    setIndex(undefined);
  }
  const allGroupRows = new Map(mapRows.map(row => [row.key, row]));
  function uiGroupBlocks(span: Range, kind: GroupKind): UiGroupBlock[] {
    const key = spanKey(span);
    const row = allGroupRows.get(key);
    const reasons: UiGroupBlock[] = [];
    if (approved) return ["group_action_unavailable"];
    if (!onSuggestGroupAlias && !onConfirmCandidateGroup && !onConfirmDraftIdentityGroup) reasons.push("group_action_unavailable");
    if (structural.replaced.has(key)) reasons.push("structural_replacement");
    if (structural.types.has(key)) reasons.push("structural_category");
    if (!row) return [...reasons, "missing_row"];
    if (row.unassigned) reasons.push("detached");
    if (row.target) reasons.push("already_linked");
    if (row.status !== "pending") reasons.push("not_pending");
    if (!row.decision) reasons.push("no_decision");
    if (row.category !== kind) reasons.push("category_mismatch");
    if (!row.canLink) reasons.push("cannot_link");
    return reasons;
  }
  const occurrenceBySpan = new Map(occurrences.map(item => [spanKey(item), item]));
  function groupCandidate({ span, candidate }: GroupedReview["members"][number]) {
    const item = occurrenceBySpan.get(spanKey(span));
    const option = item && candidate !== undefined && Number.isSafeInteger(candidate) && candidate >= 0
      ? item.candidates[candidate] : undefined;
    return item && option?.compatible !== false && option ? { item, option } : undefined;
  }
  function groupCandidateLabel(member: GroupedReview["members"][number]) {
    const option = groupCandidate(member)?.option;
    return option && (mapAliases.get(targetKey({ kind: "existing", group: option.id }))?.label ?? option.pseudonym);
  }
  function draftIdentityLabel(group: GroupedReview) {
    const target = group.draftTarget;
    if (!target || target.kind === "existing") return;
    return group.draftTargetLabel ?? mapAliases.get(targetKey(target))?.label;
  }
  const currentGroups = rawGroups.filter(group => {
    const target = group.draftTarget;
    if (target) {
      // Only a freshly prepared plan may propose a link to a draft anchor.
      // Independently check that the anchor is present in ordinary mapping,
      // not merely reachable from another proof-derived link.
      return Boolean(onConfirmDraftIdentityGroup && prepared?.groupedReview
        && target.kind !== "existing" && group.kind === "person"
        && group.members.every(member => member.candidate === undefined)
        && edits.mapping?.some(edit => spanKey(edit.span) === spanKey(target.anchor) && sameDraftTarget(edit.target, target))
        && emitted.has(spanKey(target.anchor)) && draftIdentityLabel(group));
    }
    const anchored = group.members.some(member => member.candidate !== undefined);
    if (!anchored) return true;
    if (!onConfirmCandidateGroup || !onPrepare) return false;
    const eligible = group.members.filter(member => !member.vetoes.length);
    const targets = eligible.map(member => groupCandidate(member)?.option.id);
    // Never present a partially malformed or mixed-target proposal.
    return targets.length >= 2 && targets[0] !== undefined && targets.every(id => id === targets[0]);
  });
  const groupAssessment = groupEligibility(currentGroups, uiGroupBlocks);
  function canUseGroupSpan(span: Range, kind: GroupKind) { return !uiGroupBlocks(span, kind).length; }
  function groupContext(span: Range) {
    const start = offsets.units[span.start], end = offsets.units[span.end];
    if (start === undefined || end === undefined || end <= start
      || offsets.bytes[start] !== span.start + 1 || offsets.bytes[end] !== span.end + 1) {
      return { before: "", mention: "", after: "" };
    }
    return {
      before: draft.text.slice(Math.max(0, start - 100), start), mention: draft.text.slice(start, end),
      after: draft.text.slice(end, end + 100),
    };
  }
  async function suggestGroup(groupId: number, spans: Range[], detached: boolean, expectedAlias?: string) {
    const scope = proposalScope.current;
    const group = currentGroups.find(group => group.id === groupId);
    const eligible = groupAssessment.entries.find(entry => entry.group === group)?.members ?? [];
    const rows = spans.map(span => allGroupRows.get(spanKey(span)));
    if (!onSuggestGroupAlias || busy || suggestActive.current || !scope?.open || scope.edits !== edits
      || !group || group.draftTarget || group.vetoes.length !== 0 || group.members.some(member => member.candidate !== undefined)
      || (detached && group.explicitSelection)
      || spans.length < (detached ? 1 : 2) || (detached && spans.length === group.members.length)
      || new Set(spans.map(spanKey)).size !== spans.length
      || !rows.every((row): row is MapRow => Boolean(row && row.category === group.kind))
      || spans.some(span => !eligible.some(member => spanKey(member.span) === spanKey(span)))) {
      throw "invalid_review";
    }
    const aliases = [...new Set([...mapAliases.values()].flatMap(item =>
      item.target.kind === "replacement" && item.target.alias ? [item.label, item.target.alias] : [item.label]))];
    suggestActive.current = true;
    setSuggesting(true);
    try {
      const proposed = await onSuggestGroupAlias(groupId, spans, detached, aliases, expectedAlias);
      if (proposalScope.current !== scope) throw "review_expired";
      if (!proposed.alias.trim() || !proposed.rendered.trim()
        || (expectedAlias !== undefined && expectedAlias !== proposed.alias)) throw "integrity";
      if (expectedAlias !== undefined) {
        const target = { kind: "replacement" as const, anchor: spans[0], generation: 1, alias: proposed.alias };
        setAliasSpellings(current => ({ ...current, [aliasKey(target)]: proposed.rendered }));
        // One undo snapshot and one shared target. No decision is recorded for
        // a removed or vetoed occurrence, nor on alias preparation alone.
        updateLinks(rows, target);
      }
      return proposed;
    } finally {
      suggestActive.current = false;
      setSuggesting(false);
    }
  }

  async function confirmCandidateGroup(groupId: number, spans: Range[]) {
    const scope = proposalScope.current;
    const entry = groupAssessment.entries.find(entry => entry.group.id === groupId);
    if (!onConfirmCandidateGroup || busy || suggestActive.current || !scope?.open || scope.edits !== edits
      || !entry || entry.group.draftTarget || entry.group.vetoes.length || spans.length < 2 || new Set(spans.map(spanKey)).size !== spans.length) {
      throw "invalid_review";
    }
    const selected = spans.map(span => entry.members.find(member => spanKey(member.span) === spanKey(span)));
    const expected = new Map<string, { index: number; candidate: number }>();
    for (const member of selected) {
      if (!member || member.candidate === undefined) throw "invalid_review";
      const choice = groupCandidate(member);
      if (!choice || decisions[choice.item.index]) throw "invalid_review";
      expected.set(spanKey(member.span), { index: choice.item.index, candidate: member.candidate });
    }
    suggestActive.current = true;
    setSuggesting(true);
    try {
      const confirmed = await onConfirmCandidateGroup(groupId, spans, edits);
      if (proposalScope.current !== scope) throw "review_expired";
      // The reply must acknowledge exactly this subset and the stable
      // candidate index of each base review row, or record nothing.
      if (confirmed.length !== expected.size || new Set(confirmed.map(({ span }) => spanKey(span))).size !== expected.size
        || !confirmed.every(({ span, candidate }) => typeof candidate === "number"
          && expected.get(spanKey(span))?.candidate === candidate)) {
        throw "integrity";
      }
      saveMapEdit(true);
      const next = { ...explicitDecisions };
      for (const { index, candidate } of expected.values()) next[index] = { action: "link", candidate };
      setMapping(mapReanchor(mapping.filter(edit => !expected.has(spanKey(edit.span)))));
      setAliasError(null);
      resolve(next);
    } finally {
      suggestActive.current = false;
      setSuggesting(false);
    }
  }

  async function confirmDraftIdentityGroup(groupId: number, spans: Range[]) {
    const scope = proposalScope.current;
    const entry = groupAssessment.entries.find(entry => entry.group.id === groupId);
    const target = entry?.group.draftTarget;
    if (!onConfirmDraftIdentityGroup || busy || suggestActive.current || !scope?.open || scope.edits !== edits
      || !target || !entry || entry.group.vetoes.length || spans.length === 0) throw "invalid_review";
    const selected = new Set(spans.map(spanKey));
    const eligible = new Set(entry.members.map(member => spanKey(member.span)));
    if (selected.size !== spans.length || [...selected].some(key => {
      const item = occurrenceBySpan.get(key);
      return !eligible.has(key) || !item || item.category !== "person" || decisions[item.index];
    })) throw "invalid_review";
    suggestActive.current = true;
    setSuggesting(true);
    try {
      const confirmed = await onConfirmDraftIdentityGroup(groupId, spans, edits);
      if (proposalScope.current !== scope) throw "review_expired";
      if (confirmed.length !== selected.size || new Set(confirmed.map(({ span }) => spanKey(span))).size !== selected.size
        || !confirmed.every(edit => selected.has(spanKey(edit.span)) && sameDraftTarget(edit.target, target))) {
        throw "integrity";
      }
      saveMapEdit(true);
      // Do not add a regular mapping: these proofs are replayed by Rust
      // against their original independent anchor on every preview/export.
      setIterationProofs([...iterationProofs, ...confirmed]);
      setIndex(undefined);
      setAliasError(null);
    } finally {
      suggestActive.current = false;
      setSuggesting(false);
    }
  }

  async function generatedTarget(span: Range, category: ManualSpan["category"], generation = 1): Promise<MappingTarget> {
    const changedCategory = occurrences.some(item => spanKey(item) === spanKey(span)
      && decisions[item.index]?.action === "reclassify_identity");
    if (!onSuggestAlias || structural.types.has(spanKey(span)) || changedCategory || merged.some(item => spanKey(item) === spanKey(span))) {
      return generation === 1 ? { kind: "new", anchor: span } : { kind: "replacement", anchor: span, generation };
    }
    if (suggestActive.current) throw "busy";
    suggestActive.current = true;
    setSuggesting(true);
    setAliasError(null);
    try {
      const currentAliases = [...new Set([...mapAliases.values()].flatMap(item =>
        item.target.kind === "replacement" && item.target.alias ? [item.label, item.target.alias] : [item.label]))];
      const { alias, rendered } = await onSuggestAlias(span, category, currentAliases);
      if (!alias.trim() || !rendered.trim()) throw "integrity";
      const target = { kind: "replacement" as const, anchor: span, generation, alias };
      setAliasSpellings(current => ({ ...current, [aliasKey(target)]: rendered }));
      return target;
    } finally {
      suggestActive.current = false;
      setSuggesting(false);
    }
  }

  function showAliasError(error: unknown) {
    const fallback = language === "fr" ? "Le pseudonyme n’a pas pu être préparé. Réessayez ou choisissez un pseudonyme personnalisé."
      : "The alias could not be prepared. Try again or choose a custom pseudonym.";
    setAliasError(language === "fr" ? messageFor(error, fallback, true)
      : englishReviewErrors[error as ServiceError] ?? fallback);
  }

  async function linkMapRows(rows: MapRow[], target: MappingTarget) {
    if (namesRefuse()) return;
    if (busy || rows.length === 0 || !rows.every(row => row.canLink && row.category === rows[0].category)) return;
    try {
      updateLinks(rows, target.kind === "new" && onSuggestAlias
        ? await generatedTarget(target.anchor, rows[0].category) : target);
    } catch (error) {
      showAliasError(error);
    }
  }

  async function editMapAlias(alias: MapAlias, value?: string) {
    if (namesRefuse()) return;
    const key = targetKey(alias.target);
    const rows = mapRows.filter(row => row.target && targetKey(row.target) === key && !provedKeys.has(row.key));
    if (!rows.length) return;
    const generation = alias.target.kind === "replacement" ? alias.target.generation + 1 : 1;
    try {
      const target = value || !onSuggestAlias
        ? { kind: "replacement" as const, anchor: rows[0].span, generation, alias: value }
        : await generatedTarget(rows[0].span, alias.category, generation);
      updateLinks(rows, target, true);
      const named = canonicalLabels.find(item => targetKey(item.target) === key);
      if (named) setCanonicalLabels([...canonicalLabels.filter(item => item !== named), { ...named, target }]);
    } catch (error) {
      showAliasError(error);
    }

  }
  function canonicalName(alias: MapAlias, label: string) {
    if (namesRefuse()) return;
    const value = label.trim();
    if (busy || !value || value.length > 180) return;
    saveMapEdit();
    setCanonicalLabels([...canonicalLabels.filter(item => targetKey(item.target) !== targetKey(alias.target)),
      { target: alias.target, label: value }]);
  }

  function reclassifyRows(rows: MapRow[], category: ManualSpan["category"]) {
    if (namesRefuse()) return;
    if (busy || !editableCategory(category) || !rows.length || rows.some(row => !row.canReclassify)) return;
    const changes = rows.filter(row => row.category !== category);
    if (!changes.length) return;
    saveMapEdit();
    const keys = new Set(changes.map(row => row.key));
    setSeparated(separated.filter(id => !draft.entities.some(item => item.index === id && keys.has(spanKey(item)))));
    setReclassified([...reclassified.filter(item => !keys.has(spanKey(item))), ...changes.flatMap(row => {
      const original = [...draft.entities, ...added].find(item => spanKey(item) === row.key);
      return original?.category !== category ? [{ ...row.span, category }] : [];
    })]);
    setMapping(mapReanchor(mapping.filter(edit => !keys.has(spanKey(edit.span)))));
    setIndex(undefined);
    setAliasError(null);
  }

  function mergeFragments(rows: MapRow[]) {
    if (namesRefuse()) return;
    if (busy || rows.length < 2 || rows.some(row => !row.canMergeFragments)) return false;
    const sorted = [...rows].sort((a, b) => a.span.start - b.span.start);
    const keys = new Set(rows.map(row => row.key));
    const span = { start: sorted[0].span.start, end: sorted.at(-1)!.span.end };
    if (mapRows.some(row => row.span.start < span.end && span.start < row.span.end && !keys.has(row.key))
      || sorted.some((row, i) => i > 0 && (
        sorted[i - 1].span.end > row.span.start
        || !/^[\p{Zs}’'\-‐‑–]*$/u.test(textAt({ start: sorted[i - 1].span.end, end: row.span.start }))
      ))) {
      setLocalError("invalidSelection");
      return false;
    }
    saveMapEdit();
    setSeparated(separated.filter(id => !draft.entities.some(item => item.index === id && keys.has(spanKey(item)))));
    setReclassified(reclassified.filter(item => !keys.has(spanKey(item))));
    setUnassigned(unassigned.filter(item => !keys.has(spanKey(item))));
    setMerged([...merged, { ...span, category: "person", fragments: sorted.map(row => row.span) }]);
    setMapping(mapReanchor([
      ...mapping.filter(edit => !keys.has(spanKey(edit.span))),
      { span, target: { kind: "new", anchor: span } },
    ]));
    setLocalError(null);
    setAliasError(null);
    setPickedMentions(new Set([spanKey(span)]));
    return true;
  }

  function excludeFromMap(row: MapRow) {
    if (namesRefuse()) return;
    const item = draft.entities.find(item => spanKey(item) === row.key);
    if (busy || !item || !row.canExclude) return;
    saveMapEdit();
    setUnassigned(unassigned.filter(span => spanKey(span) !== row.key));
    // Keep the draft link for reintegration. submit() excludes this span
    // and reanchors only the links that are actually sent for export.
    toggleAutomatic(item.index, false);
  }
  function restoreExcluded(row: MapRow) {
    if (namesRefuse()) return;
    const item = draft.entities.find(item => spanKey(item) === row.key);
    const pending = occurrences.find(item => spanKey(item) === row.key
      && decisions[item.index]?.action === "exclude_false_positive");
    if (!busy && pending) {
      saveMapEdit();
      const next = { ...explicitDecisions };
      delete next[pending.index];
      setDecisions(next);
      return;
    }
    if (busy || !item || !omitted.has(item.index)) return;
    saveMapEdit();
    toggleAutomatic(item.index, true);
  }
  async function addMapHits(hits: Range[], category: MapRow["category"]) {
    if (namesRefuse()) return;
    if (busy) return;
    const spans: Range[] = [];
    for (const hit of hits) {
      const start = offsets.bytes[hit.start] - 1;
      const end = offsets.bytes[hit.end] - 1;
      const value = draft.text.slice(hit.start, hit.end);
      if (start < 0 || end <= start || value.trim() !== value
        || [...draft.entities, ...pending, ...added, ...merged, ...spans].some(item => item.start < end && start < item.end)) {
        setLocalError("invalidSelection");
        return;
      }
      spans.push({ start, end });
    }
    if (!spans.length) return;
    try {
      const target = !groupable(category) ? undefined : onSuggestAlias ? await generatedTarget(spans[0], category)
        : { kind: "new" as const, anchor: spans[0] };
      saveMapEdit();
      setLocalError(null);
      setAliasError(null);
      setAdded([...added, ...spans.map(span => ({ ...span, category }))]);
      if (target) setMapping([...mapping, ...spans.map(span => ({ span, target }))]);
    } catch (error) {
      showAliasError(error);
    }
  }
  const activeCount = onPrepare ? mapRows.filter(row => row.exportState === "active").length : active.length;
  const excludedCount = mapRows.filter(row => row.status === "excluded").length;
  const range = conflict?.conflict;
  const affected = (item: Range) => item.start === range?.start && item.end === range.end;
  const issueAdded = added.findIndex(affected);
  const issueAutomatic = automatic.find(affected);
  const issuePending = occurrences.find(affected);
  const issueCategory = added[issueAdded]?.category ?? issueAutomatic?.category;
  const canSeparate = issueCategory === "person" || issueCategory === "organization";
  const replacementIssue = conflict?.issue === "replacement";
  const showIssue = range && (replacementIssue || issueAdded >= 0 || issueAutomatic || issuePending);
  const stage = approved ? "preview" : "review";
  useLayoutEffect(() => {
    title.current?.focus();
    if (body.current) body.current.scrollTop = 0;
  }, [stage]);
  const decisionHeading = useRef<HTMLHeadingElement>(null);
  const previewButton = useRef<HTMLButtonElement>(null);
  const directButton = useRef<HTMLButtonElement>(null);
  const focusAfterUpdate = useRef<"decision" | "preview" | null>(null);
  const unmappedSpans = [...added.filter(item => !structural.replaced.has(spanKey(item))), ...merged]
    .filter(item => groupable(structural.types.get(spanKey(item)) ?? item.category)
      && !mappingBySpan.has(spanKey(item)) && !unassignedKeys.has(spanKey(item)));
  const unmapped = unmappedSpans.length + unassigned.length;
  const previewDisabled = busy || unmapped > 0 || namesToConfirm > 0 || Boolean(showIssue) || Boolean(onPrepare && !prepared) || (active.length + unresolved.length + lexicalScopes.length + lexicalAutomatic === 0);
  const waitingForChecks = onPrepare && !prepared
    ? occurrences.filter(item => decisions[item.index]).length : 0;
  const remainingLexical = lexicalScopes.filter(scope => !lexicalChoices.some(choice => choice.scope === scope.index)).length;
  const remaining = unresolved.length + unmapped + waitingForChecks + remainingLexical + namesToConfirm;
  const showEffort = !approved && !localReview && (draft.nemoProfile === "experimental_s2"
    || Boolean(currentGroups.length));
  const effort = showEffort ? eligibleReviewEffort(groupAssessment,
    new Set([...unresolved, ...unmappedSpans, ...unassigned].map(spanKey))) : undefined;
  const detectedCount = new Set([...draft.entities, ...pending].map(spanKey)).size;
  const baseline = new Set(draft.entities.map(spanKey));
  const automaticCount = new Set(mapRows.filter(row => row.status === "automatic"
    && baseline.has(row.key) && row.exportState === "active").map(row => row.key)).size;
  const protectedWithoutOwner = new Set(mapRows.filter(row => row.exportState === "active"
    && !row.target && (row.category === "person" || row.category === "organization")
    && emitted.has(row.key)).map(row => row.key)).size;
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
      // The card carries the heading; the identity map shows the decision in line otherwise.
      const inline = decisionHeading.current ?? document.getElementById("review-inline-decision");
      inline?.scrollIntoView?.({ block: "nearest" });
      inline?.focus({ preventScroll: true });
    }
  });

  function jumpTo(index: number) {
    focusAfterUpdate.current = "decision";
    setIndex(index);
    setShowSuggestions(false);
    setLocalError(null);
  }

  function resolve(next: Record<number, ReviewDecision>) {
    setLocalError(null);
    setDecisions(next);
    if (onPrepare) {
      setIndex(undefined);
      if (!occurrences.some(item => !next[item.index])) focusAfterUpdate.current = "preview";
      return;
    }
    const target = [...occurrences.slice(position + 1), ...occurrences.slice(0, position)]
      .find((item) => !next[item.index]);
    if (target) jumpTo(target.index);
    else { setIndex(undefined); focusAfterUpdate.current = "preview"; }
  }


  function clearSelection() {
    savedSelection.current = null;
    savedSuggestion.current = null;
    setPreviewedSuggestion(undefined);
    setSourceChoice(null);
    setAliasError(null);
    window.getSelection()?.removeAllRanges();
    setLocalError(null);
  }

  function captureSelection() {
    const selection = source.current && selectedUnits(source.current);
    if (!selection || !documentScroll.current) return;
    if (savedSelection.current?.[0] === selection[0] && savedSelection.current[1] === selection[1]) return;
    savedSuggestion.current = null;
    setPreviewedSuggestion(undefined);
    openSourceChoice(selection, window.getSelection()?.getRangeAt(0)?.getBoundingClientRect?.());
  }

  function openSourceChoice(selection: readonly [number, number], anchor?: DOMRect) {
    if (!documentScroll.current) return;
    savedSelection.current = selection;
    setLocalError(null);
    setAliasError(null);
    const box = documentScroll.current.getBoundingClientRect();
    const left = anchor ? Math.min(Math.max(8, anchor.left - box.left), Math.max(8, box.width - 292)) : 8;
    const above = Boolean(anchor && box.bottom - anchor.bottom < 175 && anchor.top - box.top > box.bottom - anchor.bottom);
    const top = anchor ? Math.max(2,
      (above ? anchor.top - 6 : anchor.bottom + 6) - box.top + documentScroll.current.scrollTop) : 0;
    setFocusedMention(undefined);
    setSourceTarget("new");
    setSourceAlias("");
    setSourceSearch("");
    setSourceChoice({ left, top, above });
  }

  function availableSuggestion(span: Range) {
    if (!Number.isSafeInteger(span.start) || !Number.isSafeInteger(span.end) || span.start < 0 || span.end <= span.start) return false;
    const start = offsets.units[span.start];
    const end = offsets.units[span.end];
    if (offsets.bytes[start] !== span.start + 1 || offsets.bytes[end] !== span.end + 1) return false;
    const text = draft.text.slice(start, end);
    return Boolean(text) && text.trim() === text && ![...draft.entities, ...added, ...merged, ...pending, ...mapRows.map(row => row.span)]
      .some(item => item.start < span.end && span.start < item.end);
  }

  function inspectSuggestion(span: ManualSpan) {
    if (busy || !availableSuggestion(span)) return;
    clearSelection();
    setExpandedPane(null);
    setShowRaster(false);
    setPreviewedSuggestion(span);
    setFocusedSuggestion(span);
  }

  useLayoutEffect(() => {
    if (!focusedSuggestion || !source.current || !documentScroll.current) return;
    const pre = source.current;
    const span = focusedSuggestion;
    setFocusedSuggestion(undefined);
    if (!availableSuggestion(span) || pre.textContent !== draft.text) return;
    const start = offsets.units[span.start];
    const end = offsets.units[span.end];
    const mark = pre.querySelector<HTMLElement>("[data-local-suggestion]");
    if (!mark || mark.textContent !== draft.text.slice(start, end)) return;
    const pane = documentScroll.current;
    const box = pane.getBoundingClientRect();
    const rect = mark.getBoundingClientRect();
    if (rect.top < box.top || rect.bottom > box.bottom) pane.scrollTop += rect.top - box.top - Math.min(42, box.height / 3);
    savedSuggestion.current = span;
    setCategory(span.category);
    openSourceChoice([start, end], mark.getBoundingClientRect());
  }, [focusedSuggestion]);

  useLayoutEffect(() => {
    if (sourceChoice && savedSuggestion.current) suggestionForm.current?.querySelector("select")?.focus({ preventScroll: true });
  }, [sourceChoice]);

  async function addSelection(useTarget: boolean) {
    if (namesRefuse()) return;
    if (busy) return;
    const range = savedSelection.current ?? (source.current && selectedUnits(source.current));
    if (!range) { setLocalError("noSelection"); return; }
    const selected = draft.text.slice(range[0], range[1]);
    const first = range[0] + selected.length - selected.trimStart().length;
    const last = range[0] + selected.trimEnd().length;
    const span = { start: offsets.bytes[first] - 1, end: offsets.bytes[last] - 1 };
    if (savedSuggestion.current && (spanKey(savedSuggestion.current) !== spanKey(span) || !availableSuggestion(span))) {
      setLocalError("invalidSelection");
      return;
    }
    const covered = mapRows.filter(row => row.span.start < span.end && span.start < row.span.end);
    if (category === "person" && covered.length > 1 && covered.every(row => row.canMergeFragments)
      && covered[0].span.start === span.start && covered.at(-1)?.span.end === span.end) {
      if (mergeFragments(covered)) clearSelection();
      return;
    }
    if (!Number.isInteger(span.start) || !Number.isInteger(span.end) || span.start < 0 || span.end <= span.start
      || [...draft.entities, ...added, ...merged, ...pending].some(item => item.start < span.end && span.start < item.end)) {
      setLocalError("invalidSelection");
      return;
    }
    try {
      const target = useTarget && groupable(category) ? (
        sourceTarget === "new" ? onSuggestAlias ? await generatedTarget(span, category) : { kind: "new" as const, anchor: span }
          : sourceTarget === "custom" && sourceAlias.trim()
            ? { kind: "replacement" as const, anchor: span, generation: 1, alias: sourceAlias.trim() }
            : mapAliases.get(sourceTarget)?.target
      ) : undefined;
      if (useTarget && groupable(category) && !target) {
        setAliasError(language === "fr" ? "Choisissez une identité disponible ou créez-en une."
          : "Choose an available identity or create a new one.");
        return;
      }
      saveMapEdit();
      setAdded([...added, { ...span, category }]);
      if (target) setMapping([...mapping, { span, target }]);
      clearSelection();
    } catch (error) {
      showAliasError(error);
    }
  }

  function refocusSource(key?: string, reveal = true) {
    setFocusedMention(key);
    if (!reveal || !key || !source.current) return;
    const marker = source.current.querySelector<HTMLElement>(`[data-mention="${key}"]`);
    const pane = documentScroll.current;
    if (!marker || !pane) return;
    const box = pane.getBoundingClientRect();
    const part = marker.getBoundingClientRect();
    if (part.top < box.top || part.bottom > box.bottom) {
      pane.scrollTop += part.top - box.top - Math.min(42, box.height / 3);
    }
  }

  function toggleAutomatic(index: number, include: boolean) {
    if (namesRefuse()) return;
    const entity = draft.entities.find((item) => item.index === index)!;
    if (include && added.some((item) => item.start < entity.end && entity.start < item.end)) {
      setLocalError("invalidSelection");
      return;
    }
    setExcluded(include ? excluded.filter((item) => item !== index) : [...excluded, index]);
    if (!include) setSeparated(separated.filter((item) => item !== index));
    clearSelection();
  }

  async function submit(direct: boolean) {
    if (direct ? directDisabled : previewDisabled) return;
    setLocalError(null);
    const refreshed = await onApprove(edits, direct, prepared?.stamp);
    if (refreshed) setPreparation(previous => ({ edits, result: { prepared: refreshed },
      dynamic: previous?.dynamic || refreshed.groupedReview !== undefined }));
  }

  function editIssue() {
    if (issueAdded >= 0 || issueAutomatic || issuePending) saveMapEdit();
    if (issueAdded >= 0) setAdded(added.filter((_, index) => index !== issueAdded));
    else if (issueAutomatic) toggleAutomatic(issueAutomatic.index, false);
    else if (issuePending) {
      const next = { ...explicitDecisions };
      delete next[issuePending.index];
      setDecisions(next);
      jumpTo(issuePending.index);
    }
    onResolveIssue();
  }

  function separateIssue() {
    if (issueAdded >= 0 || issueAutomatic) saveMapEdit();
    if (issueAdded >= 0) {
      const { start, end } = added[issueAdded];
      const span = { start, end };
      setMapping([...mapReanchor(mapping.filter(edit => !affected(edit.span))), { span, target: { kind: "new", anchor: span } }]);
    } else if (issueAutomatic) {
      if (!separated.includes(issueAutomatic.index)) setSeparated([...separated, issueAutomatic.index]);
      setMapping(mapReanchor(mapping.filter(edit => !affected(edit.span))));
    }
    onResolveIssue();
  }

  function renderSource() {
    let cursor = 0;
    const spans = mapRows.filter(row => row.status !== "excluded").map(row => ({ ...row.span, category: row.category, exportState: row.exportState }));
    const previewKey = previewedSuggestion && availableSuggestion(previewedSuggestion) ? spanKey(previewedSuggestion) : null;
    if (previewKey && previewedSuggestion) {
      spans.push({ ...previewedSuggestion, exportState: undefined });
      spans.sort((a, b) => a.start - b.start);
    }
    const targets = new Map(mapRows.map(row => [row.key, row.target]));
    const highlights = spans.map((item) => {
      const start = offsets.units[item.start];
      const end = offsets.units[item.end];
      const before = draft.text.slice(cursor, start);
      cursor = end;
      const key = spanKey(item);
      if (key === previewKey) return <Fragment key={item.start}>{before}<mark data-local-suggestion=""
        className="source-mention-active">{draft.text.slice(start, end)}</mark></Fragment>;
      const target = targets.get(key);
      const alias = target && mapAliases.get(targetKey(target));
      function selectMention(multi: boolean) {
        setFocusedMention(key);
        setExpandedPane(null);
        setSourceReveal({ key });
        const row = mapRows.find(item => item.key === key);
        if (!row?.canLink) return;
        setPickedMentions(previous => {
          if (!multi) return new Set([key]);
          const next = new Set(previous);
          if (next.has(key)) next.delete(key); else next.add(key);
          return next;
        });
      }
      return <Fragment key={item.start}>{before}<mark title={copy.categories[item.category]} data-mention={key} data-export-state={item.exportState}
        className={focusedMention === key || pickedMentions.has(key) ? "source-mention-active" : undefined}
        style={{ "--mention-color": alias ? identityColor(alias) : undefined } as CSSProperties}
        tabIndex={0} role="button" aria-pressed={pickedMentions.has(key)}
        onClick={event => {
          if (window.getSelection()?.isCollapsed === false) return;
          selectMention(event.ctrlKey || event.metaKey);
        }}
        onKeyDown={event => {
          if (event.key === "Enter" || event.key === " ") { event.preventDefault(); selectMention(event.ctrlKey || event.metaKey); }
        }}>{draft.text.slice(start, end)}</mark></Fragment>;
    });
    return <pre ref={source} className="review-preview" aria-label={copy.source} tabIndex={0}
      onMouseUp={captureSelection} onKeyUp={captureSelection}>
      {highlights}{draft.text.slice(cursor)}
    </pre>;
  }

  const fallback = approved ? copy.retryExport : copy.retryPreview;
  const errorText = error == null ? null : language === "fr" ? messageFor(error, fallback, true)
    : englishReviewErrors[error as ServiceError] ?? fallback;

  const ocrGaps = draft.ocrReviewed
    ? [...draft.text.matchAll(/\[(?:PASSAGE ILLISIBLE NON TRANSCRIT|ZONE MANUSCRITE NON TRANSCRITE|PAGE NON TRANSCRITE(?: \/ PAGE NOT TRANSCRIBED)?)\]/g)].length : 0;

  const validatorProgress = localAdvice.progress && "eligible" in localAdvice.progress ? localAdvice.progress : undefined;
  const scanProgress = augmentation.progress && "totalWindows" in augmentation.progress ? augmentation.progress : undefined;
  const scanActive = augmentation.status === "starting" || augmentation.status === "running";
  const scanComplete = augmentation.status === "complete" && Boolean(scanProgress
    && scanProgress.coveredBytes === scanProgress.sourceBytes && scanProgress.failedWindows === 0
    && scanProgress.unexaminedWindows === 0 && scanProgress.examinedWindows === scanProgress.totalWindows
    && !scanProgress.cancelled && !augmentation.augmentation?.unavailable && !augmentation.augmentation?.windowLimitReached);
  const localSuggestions = (augmentation.augmentation?.suggestions ?? []).filter(({ span }) => availableSuggestion(span));
  const readScanBudget = parseAssistanceBudget(scanBudget);
  const readValidatorBudget = parseAssistanceBudget(validatorBudget);

  const contextualAdvice = current && current.reason !== "identifier" && validatorEnabled && !decisions[current.index] && <Fragment>
    {assistance && ["idle", "failed", "cancelled", "complete"].includes(localAdvice.status) && <>
      <AssistanceBudget label={tr("Lots maximum (facultatif)", "Maximum batches (optional)")}
        all={tr("Tous les lots", "All batches")} value={validatorBudget} onChange={setValidatorBudget} />
      <button type="button" className="text-button" disabled={busy || readValidatorBudget === null}
        onClick={() => localAdvice.start(readValidatorBudget ?? undefined)}>
        {localAdvice.status === "complete" ? tr("Relancer l’avis local", "Restart local advice")
          : tr("Solliciter l’avis local", "Request local advice")}
      </button>
    </>}
    {(localAdvice.status === "starting" || localAdvice.status === "running") && <>
      <span role="status">{localAdvice.waitingForModel ? tr("Avis en attente du modèle local…", "Waiting for the local model…") : tr("Avis local en cours…", "Local advice running…")}</span>
      <button type="button" className="text-button" onClick={localAdvice.cancel}>{tr("Arrêter l’avis local", "Stop local advice")}</button>
    </>}
    {localAdvice.status === "cancelling" && <small role="status">{tr("Arrêt de l’avis local…", "Stopping local advice…")}</small>}
    {(!assistance || localAdvice.status === "failed") && <small role="status">{tr("Avis local indisponible. La revue reste inchangée.", "Local advice unavailable. Review is unchanged.")}</small>}
    {localAdvice.status === "cancelled" && <small role="status">{tr("Avis local arrêté.", "Local advice stopped.")}</small>}
    {validatorProgress && <small role="status" className="review-validator-progress"
      data-examined={validatorProgress.examined} data-eligible={validatorProgress.eligible}
      data-abstentions={validatorProgress.abstentions} data-invalid={validatorProgress.invalid} data-unexamined={validatorProgress.unexamined}>
      {tr(`Avis pour ${validatorProgress.examined} / ${validatorProgress.eligible} occurrences ; ${validatorProgress.abstentions} abstentions, ${validatorProgress.invalid} invalides, ${validatorProgress.unexamined} non examinées.`,
        `Advice for ${validatorProgress.examined} / ${validatorProgress.eligible} occurrences; ${validatorProgress.abstentions} abstained, ${validatorProgress.invalid} invalid, ${validatorProgress.unexamined} not examined.`)}
    </small>}
    {localAdvice.status === "complete" && (() => {
      const hint = localAdvice.suggestions?.find(item => spanKey(item.span) === spanKey(current));
      const suggestion = hint?.suggestion;
      return <small role="status">{tr("Avis local, à vérifier : ", "Local advice, verify it: ")}
        {suggestion === "protect" ? tr("masquer", "protect") + (hint?.category ? " · " + copy.categories[hint.category] : "")
          : suggestion === "keep" ? tr("conserver", "keep")
          : tr("pas de recommandation", "no recommendation")}.
        {" "}{tr("Aucune décision n’a été appliquée.", "No decision was applied.")}</small>;
    })()}
  </Fragment>;

  return <main className={approved ? "review-workspace" : "review-workspace review-with-action"} aria-labelledby={approved ? "review-title" : "review-workspace-label"} lang={language}
    onDragOver={(event) => event.preventDefault()} onDrop={(event) => event.preventDefault()}>
    {!approved && <span id="review-workspace-label" className="sr-only">{copy.review}</span>}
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
            <div><h1 ref={title} tabIndex={-1} id="review-title">{approved ? (previewRequested ? copy.preview : copy.readyToExport) : draft.filename}</h1>
              {(context || approved) && <p className="review-path">{context}
                {approved && <>{context && <span aria-hidden="true"> / </span>}{draft.filename}</>}</p>}
              {draft.detectionEngine === "nemo" && <p className="review-path">
                {tr("Moteur NeMo-compatible", "NeMo-compatible engine")}
                {draft.nemoLlmEnabled === false && tr(" · Sans Qwen", " · Without Qwen")}
                {draft.nemoLlmEnabled === true && tr(" · Avec Qwen", " · With Qwen")}
                {draft.nemoProfile === "experimental_s2" && tr(" · S2 n°2 expérimental", " · S2 #2 experimental")}
                {draft.nemoProfile === "legal_fr" && tr(" · Profil juridique français", " · French legal profile")}
                {draft.nemoProfile === "reference" && tr(" · Profil de référence", " · Reference profile")}
                {draft.nemoMapping && tr(
                  ` · ${draft.nemoMapping.nativeEntities} entité(s) NeMo ; ${draft.nemoMapping.preservedByProfile} conservée(s) en clair par le profil ; ${draft.nemoMapping.coveredByIndependentRule} déjà protégée(s) par une règle.`,
                  ` · ${draft.nemoMapping.nativeEntities} NeMo entities; ${draft.nemoMapping.preservedByProfile} preserved by the profile; ${draft.nemoMapping.coveredByIndependentRule} already protected by a rule.`,
                )}
                {!!draft.nemoMapping?.partialIndependentConflicts && tr(
                  ` · ${draft.nemoMapping.partialIndependentConflicts} chevauchement(s) avec une règle indépendante ; ${draft.nemoMapping.neutralFragmentsToReview ?? 0} portion(s) en revue obligatoire, sans rattachement d’identité.`,
                  ` · ${draft.nemoMapping.partialIndependentConflicts} overlap(s) with an independent rule; ${draft.nemoMapping.neutralFragmentsToReview ?? 0} range(s) require review without identity linking.`,
                )}
              </p>}
              {draft.format === "pdf" && <details className="review-document-note">
                <summary>{language === "fr" ? "Format et mise en page" : "Format and layout"}</summary>
                <p>{draft.ocrReviewed ? copy.ocrLayout : copy.pdfLayout}</p>
              </details>}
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
            <span>{approved ? copy.confirmed(approved.substitutions) : tr(
              `${activeCount} ${activeCount === 1 ? "substitution active" : "substitutions actives"}`,
              `${activeCount} active replacement${activeCount === 1 ? "" : "s"}`)}</span>
            {!approved && namesReview && <span className={namesToConfirm > 0 ? "review-count-pending" : "review-decided"}>
              {tr(`Noms à confirmer : ${namesToConfirm}`, `Names to confirm: ${namesToConfirm}`)}</span>}
            {!approved && hybridReview && <span>{tr(`Substitutions nominales automatiques prévues : ${lexicalAutomatic}`,
                `Planned automatic name replacements: ${lexicalAutomatic}`)}</span>}
            {approved?.automaticMasks !== undefined ? <span>{copy.automaticMasks(approved.automaticMasks)}</span> : null}
            <span className={!approved && remaining > 0 ? "review-count-pending" : "review-decided"}>
              {effort ? tr(`Décisions restantes (estimation prudente) : ${effort.conservative}`, `Remaining decisions (conservative estimate): ${effort.conservative}`)
                : copy.remaining(approved ? 0 : remaining)}
            </span>
            {effort && <>
              <span>{tr(`Mentions détectées dans le plan : ${detectedCount}`, `Detected mentions in plan: ${detectedCount}`)}</span>
              <span>{tr(`Substitutions automatiques : ${automaticCount}`, `Automatic replacements: ${automaticCount}`)}</span>
              <span>{tr(`Groupes confirmables ensemble : ${effort.collective} (${effort.covered} mentions)`,
                `Collectively confirmable groups: ${effort.collective} (${effort.covered} mentions)`)}</span>
              <span>{tr(`Propositions à sélectionner : ${effort.explicit} · concurrentes : ${effort.contested}`,
                `Proposals requiring selection: ${effort.explicit} · overlapping: ${effort.contested}`)}</span>
              <span>{tr(`Couvertes par un groupe utilisable (sélection incluse, sans doublon) : ${groupAssessment.totals.coveredDistinct} / ${groupAssessment.totals.proposedDistinct}`,
                `Covered by a usable proposal (selection included, distinct): ${groupAssessment.totals.coveredDistinct} / ${groupAssessment.totals.proposedDistinct}`)}</span>
              <span>{tr(`En attente : proposées mais inutilisables en groupe : ${effort.workload.pendingProposedButUnavailable}`,
                `Pending: proposed but unavailable for grouping: ${effort.workload.pendingProposedButUnavailable}`)}</span>
              <span>{tr(`En attente : jamais proposées en groupe : ${effort.workload.pendingNeverProposed}`,
                `Pending: never proposed in a group: ${effort.workload.pendingNeverProposed}`)}</span>
              <span>{tr(`Mentions en attente de décision : ${effort.pending}`, `Mentions awaiting a decision: ${effort.pending}`)}</span>
              <span>{tr(`Mentions sans groupe utilisable : ${effort.isolated}`, `Mentions without a usable group: ${effort.isolated}`)}</span>
              <span>{tr(`Décisions (borne basse si les groupes sont acceptés) : ${effort.minimum}`,
                `Decisions (lower bound if groups are accepted): ${effort.minimum}`)}</span>
              <span>{tr(`Mentions protégées dans l’aperçu sans attribution : ${protectedWithoutOwner}`,
                `Protected mentions in preview without assignment: ${protectedWithoutOwner}`)}</span>
              <span>{tr(`Vérifications en attente : ${waitingForChecks}`, `Pending checks: ${waitingForChecks}`)}</span>
              <span>{tr("La borne basse suppose des sélections compatibles ; elle peut être inatteignable si des groupes se concurrencent. Les sélections, lectures et corrections ne sont pas des gestes mesurés.",
                "The lower bound assumes compatible selections and may be unattainable when proposals overlap. Selection, reading and corrections are not measured gestures.")}</span>
            </>}
            {!approved && <span>{tr(
              `${excludedCount} ${excludedCount === 1 ? "écartée" : "écartées"}`,
              `${excludedCount} excluded`)}</span>}
            {approved && <span>{copy.allResolved}</span>}
          </div>

        </div>
      </div>
    </header>

    {(!approved || onSaveDiagnostic) && <div className="review-action-bar">
      <div className="review-frame">
        {!approved && <>
          <p role="status">{unmapped > 0
            ? (language === "fr" ? `${unmapped} mention(s) à associer avant export.` : `Link ${unmapped} mention(s) before export.`)
            : waitingForChecks > 0 ? tr("Vérification des décisions…", "Checking the decisions…")
            : unresolved.length > 0 ? copy.reviewProgress(occurrences.length - unresolved.length, occurrences.length)
            : active.length > 0 ? (occurrences.length > 0 ? copy.allResolved : copy.noDecisions)
              : copy.needSubstitution}</p>
          {(preparationError != null || conflict && !showIssue) && openAnswers === 0 && !approved && <div role="alert">
            <p>{tr("Impossible de préparer des remplacements fiables.", "The replacements could not be verified.")} {preparationText(preparationError)} {preparationError != null
              && <span>{tr("(code : ", "(code: ")}{preparationCode(preparationError)})</span>}</p>
            {past.length > 0 && <button type="button" className="button" disabled={busy} onClick={undoLast}>
              {tr("Annuler la dernière action", "Undo the last action")}
            </button>}
            <button type="button" className="button" disabled={busy}
              onClick={() => { setPreparation(undefined); setPreparationRetry(attempt => attempt + 1); }}>
              {tr("Réessayer", "Retry")}
            </button>
          </div>}
          {unresolved.length > 0 && <p>{copy.automaticPending}</p>}
          <div className="review-controls">
            {occurrences.length > 0 && <button className="button" type="button" disabled={busy}
              onClick={openDecisions}>{copy.decisions} ({unresolved.length})</button>}
            <button ref={previewButton} className="button" type="button" disabled={previewDisabled} onClick={() => submit(false)}>
              {copy.preview}
            </button>
            <button ref={directButton} className="button primary review-preview-action" type="button"
              disabled={directDisabled} onClick={() => submit(true)}>
              {draft.ocrReviewed ? copy.exportMarkdown : copy.export}<ArrowRight size={17} aria-hidden="true" />
            </button>
          </div>
        </>}
        {onSaveDiagnostic && <>
          <div className="review-controls review-diagnostic-actions" role="group"
            aria-label={tr("Exports du diagnostic", "Diagnostic exports")}>
            <button type="button" className="button" disabled={busy || diagnosticState === "saving"}
              onClick={() => void saveDiagnostic(false)}>{tr("Exporter le diagnostic JSON", "Export JSON diagnostic")}</button>
            <button type="button" className="button" disabled={busy || diagnosticState === "saving"}
              onClick={() => diagnosticDialog.current?.showModal()}>
              {tr("Exporter la trace détaillée locale", "Export detailed local trace")}
            </button>
          </div>
          {diagnosticState === "saved" && <p role="status">{tr("Diagnostic enregistré.", "Diagnostic saved.")}</p>}
          {diagnosticState === "failed" && <p role="alert">{tr("Le diagnostic n’a pas été enregistré. Choisissez un nouveau fichier JSON local.",
            "The diagnostic was not saved. Choose a new local JSON file.")}</p>}
          <dialog ref={diagnosticDialog} className="review-diagnostic-dialog"
            aria-labelledby="review-trace-title" aria-describedby="review-trace-privacy review-trace-stage">
            <h2 id="review-trace-title">{tr("Trace détaillée locale", "Detailed local trace")}</h2>
            <p id="review-trace-privacy">{tr(
              "Trace confidentielle : positions et scores inclus, sans texte. Gardez cette trace sur cet appareil ; pour un partage, utilisez seulement le diagnostic agrégé.",
              "Confidential trace: contains positions and scores, not source text. Keep this trace on this device; for sharing, use only the aggregate diagnostic.",
            )}</p>
            <p id="review-trace-stage">{tr(
              approved
                ? "L’aperçu validé et les ajouts de sécurité sont inclus, pas la preuve de publication."
                : "Après validation de l’aperçu, enregistrez la trace de nouveau pour comparer au plan final.",
              approved
                ? "Includes the approved preview and safety additions, not proof of publication."
                : "Save the trace again after preview approval to compare with the final plan.",
            )}</p>
            <div className="review-controls">
              <button type="button" className="button" autoFocus onClick={() => diagnosticDialog.current?.close()}>
                {tr("Annuler l’export", "Cancel export")}
              </button>
              <button type="button" className="button primary"
                onClick={() => { diagnosticDialog.current?.close(); void saveDiagnostic(true); }}>
                {tr("Continuer vers l’enregistrement", "Continue to save")}
              </button>
            </div>
          </dialog>
        </>}
      </div>
    </div>}

    <div className="review-scroll" ref={body}>
      {!approved && augmentationEnabled && <details className="review-frame review-meta review-augmentation"
        data-state={!assistance ? "failed" : augmentation.status}
        data-source-bytes={scanProgress?.sourceBytes} data-covered-bytes={scanProgress?.coveredBytes}
        data-total-windows={scanProgress?.totalWindows} data-examined-windows={scanProgress?.examinedWindows}
        data-failed-windows={scanProgress?.failedWindows} data-unexamined-windows={scanProgress?.unexaminedWindows}>
        <summary>{tr("Pistes du modèle local à vérifier", "Local model suggestions to review")} ({localSuggestions.length})
          {scanActive && tr(" · En cours", " · Running")}
        </summary>
        <p role="status">{!assistance || augmentation.status === "failed"
          ? tr("Recherche locale indisponible. La revue déterministe reste disponible.", "Local search unavailable. The deterministic review is available.")
          : augmentation.status === "cancelling" ? tr("Arrêt de la recherche locale…", "Stopping local search…")
            : augmentation.status === "cancelled" ? tr("Recherche locale arrêtée. Aucune modification appliquée.", "Local search stopped. No changes were applied.")
            : augmentation.status === "complete" ? scanComplete
              ? tr("Recherche locale terminée : document parcouru.", "Local search finished: document scanned.")
              : tr("Recherche locale terminée avec couverture partielle.", "Local search finished with partial coverage.")
            : augmentation.waitingForModel ? tr("Recherche en attente du modèle local. Vous pouvez continuer la revue.", "Search waiting for the local model. You can continue reviewing.")
              : tr("Recherche locale en cours. Vous pouvez continuer la revue.", "Local search running. You can continue reviewing.")}</p>
        {scanProgress && <p>{tr(
          `${scanProgress.coveredBytes} / ${scanProgress.sourceBytes} octets couverts ; fenêtres : ${scanProgress.examinedWindows} / ${scanProgress.totalWindows} examinées, ${scanProgress.failedWindows} en échec, ${scanProgress.unexaminedWindows} non examinées.`,
          `${scanProgress.coveredBytes} / ${scanProgress.sourceBytes} bytes covered; windows: ${scanProgress.examinedWindows} / ${scanProgress.totalWindows} examined, ${scanProgress.failedWindows} failed, ${scanProgress.unexaminedWindows} not examined.`)}</p>}
        {scanActive && <button type="button" className="text-button" onClick={augmentation.cancel}>{tr("Arrêter la recherche locale", "Stop local search")}</button>}
        {assistance && ["failed", "cancelled", "complete"].includes(augmentation.status) && <>
          <AssistanceBudget label={tr("Fenêtres maximum (facultatif)", "Maximum windows (optional)")}
            all={tr("Toutes les fenêtres", "All windows")} value={scanBudget} onChange={setScanBudget} />
          <button type="button" className="text-button" disabled={readScanBudget === null}
            onClick={() => augmentation.start(readScanBudget ?? undefined)}>{tr("Relancer la recherche locale", "Restart local search")}</button>
        </>}
        {augmentation.augmentation?.windowLimitReached && <p>{tr(
          "Limite atteinte : le document n’a pas été entièrement parcouru.",
          "Limit reached: the entire document was not scanned.")}</p>}
        {Boolean(augmentation.augmentation?.withheldConflicts) && <p>{tr(
          "Les pistes qui chevauchent des détections ont été écartées.",
          "Suggestions overlapping detections were withheld.")}</p>}
        {localSuggestions.length > 0 && <>
          <p>{tr("Aucune substitution n’a été ajoutée. Vérifiez la piste dans le texte avant de l’ajouter.",
            "No substitutions were added. Check the suggestion in the source before adding it.")}</p>
          <ul>{localSuggestions.map(({ span, category }) => <li key={spanKey(span)}>
            <bdi>{textAt(span)}</bdi> · {copy.categories[category]} · {copy.line(locateLine(lines, offsets.units[span.start]))}
            {" "}<button type="button" className="text-button" disabled={busy}
              onClick={() => inspectSuggestion({ ...span, category })}>{tr("Voir et vérifier", "Locate and verify")}</button>
          </li>)}</ul>
        </>}
      </details>}
      <div className="review-frame review-content">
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
        </> : <ReviewSplit expanded={expandedPane} english={language === "en"}>
          <div className="review-split-controls">
            <button type="button" className="text-button" onClick={() => setExpandedPane(expandedPane === "source" ? null : "source")}>
              {expandedPane === "source" ? (language === "fr" ? "Deux panneaux" : "Both panes") : copy.original}</button>
            <button type="button" className="text-button" onClick={() => setExpandedPane(expandedPane === "map" ? null : "map")}>
              {expandedPane === "map" ? (language === "fr" ? "Deux panneaux" : "Both panes") : (language === "fr" ? "Agrandir les correspondances" : "Expand mappings")}</button>
          </div>
          <section className="review-document-panel" aria-label={copy.original} hidden={expandedPane === "map"}>
            <div className="review-document-title"><h2>{copy.original}</h2>
              {sourceRaster && <button className="text-button" type="button" aria-pressed={showRaster}
                onClick={() => { clearSelection(); setShowRaster(!showRaster); }}>
                {showRaster ? (language === "fr" ? "Texte sélectionnable" : "Selectable text")
                  : (language === "fr" ? `Afficher la page ${sourceRaster.page + 1} du PDF` : `Show PDF page ${sourceRaster.page + 1}`)}
              </button>}
            </div>
            <div className="review-document-scroll" ref={documentScroll}>
              {showRaster && sourceRaster
                ? <img className="review-source-raster" src={`data:image/png;base64,${sourceRaster.image}`}
                  alt={language === "fr" ? `Vue d’origine de la page ${sourceRaster.page + 1}` : `Original view of page ${sourceRaster.page + 1}`} />
                : renderSource()}
              {sourceChoice && <form ref={suggestionForm} className="review-selection-action" aria-label={language === "fr" ? "Ajouter cette mention" : "Add this mention"}
                style={{ left: sourceChoice.left, top: sourceChoice.top, transform: sourceChoice.above ? "translateY(-100%)" : undefined }} onSubmit={event => { event.preventDefault(); void addSelection(true); }}>
                {savedSelection.current && <strong className="review-selected-text">
                  {draft.text.slice(savedSelection.current[0], savedSelection.current[1])}</strong>}
                <label>{copy.selectCategory}<select value={category} disabled={busy}
                  onChange={event => { setCategory(event.target.value as ManualSpan["category"]); setSourceTarget("new"); }}>
                  {Object.entries(copy.categories).filter(([key]) => key !== "sensitive_data" || draft.detectionEngine === "nemo").map(([key, label]) => <option key={key} value={key}>{label}</option>)}
                </select></label>
                {groupable(category) && <>
                  {onPrepare && <label>{tr("Rechercher une identité", "Find an identity")}
                    <input type="search" value={sourceSearch} onChange={event => {
                      setSourceSearch(event.target.value); setSourceTarget("new");
                    }}/></label>}
                  <label>{tr("Identité cible", "Target identity")}<select value={sourceTarget}
                    onChange={event => setSourceTarget(event.target.value)}>
                    <option value="new">{onPrepare
                      ? category === "person" ? tr("Créer une nouvelle personne", "Create a new person")
                        : category === "location" ? tr("Créer un nouveau lieu", "Create a new place")
                          : tr("Créer une nouvelle organisation", "Create a new organization")
                      : tr("Nouvelle identité (générée)", "New identity (generated)")}</option>
                    <option value="custom">{tr("Créer avec un pseudonyme personnalisé", "Create with a custom alias")}</option>
                    {[...mapAliases.values()].filter(alias => alias.category === category
                      && searchableLabel((alias.original ?? "") + " " + alias.label).includes(searchableLabel(sourceSearch.trim())))
                      .sort((a, b) => (a.original ?? a.label).localeCompare(b.original ?? b.label))
                      .map(alias => <option key={targetKey(alias.target)} value={targetKey(alias.target)}>
                        {alias.original ? `${alias.original} — alias ${alias.label}` : alias.label}
                      </option>)}
                  </select></label>
                </>}
                {onPrepare && <small>{tr("Ce rattachement remplace le passage à l’export. Laissez un rôle générique tel quel si le document doit le conserver.",
                  "Linking here replaces the passage on export. Leave a generic role unchanged if the document needs to preserve it.")}</small>}
                {sourceTarget === "custom" && <input aria-label={language === "fr" ? "Pseudonyme personnalisé" : "Custom pseudonym"}
                  value={sourceAlias} maxLength={100} onChange={event => setSourceAlias(event.target.value)} />}
                {(localError || aliasError) && <ReviewError text={localError ? copy[localError] : aliasError} />}
                <div className="review-controls">
                  <button type="submit" className="button primary" disabled={busy || (sourceTarget === "custom" && !sourceAlias.trim())}>
                    {suggesting ? (language === "fr" ? "Préparation…" : "Preparing…") : language === "fr" ? "Ajouter cette mention" : "Add this mention"}</button>
                  <button type="button" className="text-button" disabled={busy} onClick={clearSelection}>{language === "fr" ? "Annuler" : "Cancel"}</button>
                </div>
              </form>}
            </div>
            {!showRaster && <details className="review-disclosure review-source-fallback">
              <summary>{language === "fr" ? "Autre ajout manuel" : "Other manual addition"}</summary>
              <label>{copy.selectCategory} <select value={category} disabled={busy}
                onChange={event => setCategory(event.target.value as ManualSpan["category"])}>
                {Object.entries(copy.categories).filter(([key]) => key !== "sensitive_data" || draft.detectionEngine === "nemo").map(([key, label]) => <option key={key} value={key}>{label}</option>)}
              </select></label>
              <button type="button" className="button" disabled={busy}
                onMouseDown={event => event.preventDefault()} onClick={() => void addSelection(true)}>{copy.add}</button>
            </details>}
          </section>
          <div className="review-mapping-panel" hidden={expandedPane === "source"}>
            <IdentityMap rows={mapRows} aliases={[...mapAliases.values()]} text={draft.text}
              proposals={(onSuggestGroupAlias || onConfirmCandidateGroup || onConfirmDraftIdentityGroup) && currentGroups.length ? {
                groups: currentGroups, assessment: groupAssessment, canUse: canUseGroupSpan, context: groupContext,
                focus: span => refocusSource(spanKey(span)), prepare: suggestGroup,
                confirmCandidate: onConfirmCandidateGroup ? confirmCandidateGroup : undefined, candidateLabel: groupCandidateLabel,
                confirmDraftIdentity: onConfirmDraftIdentityGroup ? confirmDraftIdentityGroup : undefined, draftIdentityLabel,
                proposalRevision: usesDynamicProposals ? prepared?.stamp : undefined,
              } : undefined}
              disabled={busy} english={language === "en"} undo={past.length > 0} redo={future.length > 0}
              onUndo={undoLast}
              onRedo={() => {
                const state = future[0];
                if (!state) return;
                setPast([...past, snapshot()]); setFuture(future.slice(1)); restoreMap(state);
              }}
              onLink={(rows, target) => void linkMapRows(rows, target)} onExclude={excludeFromMap} onRestore={restoreExcluded} onAdd={(_value, category, start, end) => addMapHits([{ start, end }], category)}
              onAddBatch={(hits, kind) => void addMapHits(hits, kind)} onAlias={(alias, value) => void editMapAlias(alias, value)}
              onDetach={rows => { if (rows.length) void linkMapRows(rows, { kind: "new", anchor: rows[0].span }); }}
              onReclassify={reclassifyRows} onMergeFragments={mergeFragments} onCanonical={canonicalName}
              focused={focusedMention} reveal={sourceReveal} picked={pickedMentions} setPicked={setPickedMentions}
              onFocusMention={key => { setSourceReveal(undefined); refocusSource(key); }} onDecisions={openDecisions}
              onRemoveAlias={onPrepare ? removeMapAlias : undefined}
              neutralCount={onPrepare ? neutralEligible.length : 0} onMaskNeutral={maskAmbiguousPeople}
              onResolvePending={onPrepare && !localReview ? resolvePendingRows : undefined}
              onReclassifyPending={onPrepare && !localReview ? reclassifyPendingRows : undefined}
              categoryLabels={copy.categories} onOriginal={() => { setExpandedPane(null); source.current?.focus(); }}
              onRemove={(row) => {
                if (namesRefuse()) return;
                saveMapEdit();
                setAdded(added.filter(item => spanKey(item) !== row.key));
                setMerged(merged.filter(item => spanKey(item) !== row.key));
                setReclassified(reclassified.filter(item => spanKey(item) !== row.key));
                setMapping(mapReanchor(mapping.filter(edit => spanKey(edit.span) !== row.key)));
                setUnassigned(unassigned.filter(span => spanKey(span) !== row.key));
                setLocalError(null);
              }}
              onDecision={(row) => {
                const item = occurrences.find(item => spanKey(item) === row.key);
                if (item) {
                  if (index === item.index) setIndex(undefined);
                  else jumpTo(item.index);
                }
              }}
              decisionKey={current && spanKey(current)}
              showCompetingDecision={reviewLocalChoices}
              decisionAdvice={contextualAdvice}
              decisionCard={current && <>
                {onPrepare && current.reason !== "identifier" && !reviewLocalChoices && <div className="review-controls">
                  <button type="button" className="text-button" aria-expanded={showSuggestions}
                    onClick={() => setShowSuggestions(!showSuggestions)}>{tr("Suggestions facultatives", "Optional suggestions")}</button>
                </div>}
                {(!onPrepare || localReview || current.reason === "identifier" || showSuggestions
                  || reviewLocalChoices) && <DecisionCard key={current.index} item={current} choices={compatible} decision={decisions[current.index]}
                text={draft.text} units={offsets.units} copy={copy} busy={busy}
                identifierCopies={sameIdentifier.length + 1} heading={decisionHeading}
                onChoose={(decision) => {
                  if (decision.action === "link" && !current.candidates[decision.candidate]?.compatible) return;
                  saveMapEdit();
                  setMapping(mapReanchor(mapping.filter(edit => spanKey(edit.span) !== spanKey(current))));
                  const next = { ...explicitDecisions, [current.index]: decision };
                  for (const item of sameIdentifier) next[item.index] = decision;
                  resolve(next);
                }}
                competingHint={tr("Plusieurs titulaires possibles. Consultez le contexte et choisissez pour cette occurrence seulement.",
                  "Multiple possible holders. Check the context and choose for this occurrence only.")}
                incompatibleHint={tr("Rattachement non autorisé", "Link not allowed")}
                onLinkAll={(id) => {
                  if (!compatible.length || current.candidates.length !== 1 || current.candidates[0].id !== id) return;
                  saveMapEdit();
                  const next = { ...explicitDecisions };
                  const affectedKeys = new Set([current, ...compatible].map(spanKey));
                  setMapping(mapReanchor(mapping.filter(edit => !affectedKeys.has(spanKey(edit.span)))));
                  for (const item of [current, ...compatible]) {
                    next[item.index] = { action: "link", candidate: item.candidates.findIndex((candidate) => candidate.id === id) };
                  }
                  resolve(next);
                }} />}</>} />
          </div>
        </ReviewSplit>}
        {!approved && (groupedQuestions.length > 0 || groupNotice !== null) && <section className="review-frame review-meta names-groups" aria-label={tr("Réponses groupées", "Grouped answers")}>
          <h2>{tr("Réponses groupées par catégorie", "Answers grouped by category")}</h2>
          <p>{tr("Chaque action ne concerne que les questions encore ouvertes d’une seule catégorie. Chaque question reste modifiable ensuite.",
            "Each action only covers the still-open questions of a single category. Each question stays editable afterwards.")}</p>
          {groupNotice && <p role="status">{tr(
            `${groupNotice.applied} appliquée${groupNotice.applied > 1 ? "s" : ""}, ${groupNotice.left} à traiter une par une.`,
            `${groupNotice.applied} applied, ${groupNotice.left} to handle one by one.`)}</p>}
          <ul>{groupedQuestions.map(([category, items]) => <li key={category}>
            <strong>{copy.categories[category]}</strong> ({items.length}){" "}
            <button type="button" className="button" disabled={busy}
              onClick={() => setGroupConfirm({ category, kind: "propose" })}>{tr(`Appliquer la proposition à toutes (${items.length})`, `Apply the proposal to all (${items.length})`)}</button>{" "}
            {items.some(keepable) && <button type="button" className="button" disabled={busy}
              onClick={() => setGroupConfirm({ category, kind: "keep" })}>{tr(`Laisser en clair toutes (${items.filter(keepable).length})`, `Leave all in clear (${items.filter(keepable).length})`)}</button>}
            {groupConfirm !== null && groupConfirm.category === category && <div role="alertdialog" aria-label={tr("Confirmer l’action groupée", "Confirm the grouped action")}>
              <p>{groupConfirm.kind === "keep"
                ? tr(`${items.filter(keepable).length} valeur(s) de la catégorie « ${copy.categories[category]} » resteront en clair dans le document exporté.`,
                  `${items.filter(keepable).length} value(s) of the “${copy.categories[category]}” category will stay in clear in the exported document.`)
                : tr(`Appliquer la proposition à ${items.length} question(s) de la catégorie « ${copy.categories[category]} » : remplacement par un pseudonyme, ou masque neutre quand il est autorisé.`,
                  `Apply the proposal to ${items.length} question(s) of the “${copy.categories[category]}” category: replacement by a pseudonym, or neutral mask where allowed.`)}</p>
              <button type="button" className="button primary" disabled={busy}
                onClick={() => answerGroup(category, groupConfirm.kind)}>{tr(`Confirmer (${groupConfirm.kind === "keep" ? items.filter(keepable).length : items.length})`, `Confirm (${groupConfirm.kind === "keep" ? items.filter(keepable).length : items.length})`)}</button>{" "}
              <button type="button" className="text-button" onClick={() => setGroupConfirm(null)}>{tr("Annuler", "Cancel")}</button>
            </div>}
          </li>)}</ul>
        </section>}
        {!approved && draft.names && <NamesMap names={draft.names} actions={draft.nameDecisions ?? []}
          droppedDecisions={droppedDecisions} busy={busy} english={language === "en"}
          error={namesErrorFrom === "names" ? namesError : null}
          onDecide={actions => void decideNames(actions)} />}
        {!approved && draft.names && <ValueSections names={draft.names} actions={draft.nameDecisions ?? []}
          questions={valueQuestions} busy={busy} english={language === "en"} categories={copy.categories}
          error={namesErrorFrom === "values" ? namesError : null}
          onAnswer={answerQuestions} onDecide={actions => void decideNames(actions, "values")}
          excerpt={span => <Excerpt text={draft.text} start={offsets.units[span.start]} end={offsets.units[span.end]} />} />}
        {!approved && lexicalScopes.length > 0 && <section className="review-frame review-meta" aria-label={tr("Groupes lexicaux CP4", "CP4 lexical groups")}>
          <h2>{tr("Groupes lexicaux CP4", "CP4 lexical groups")}</h2>
          <p>{tr("Ces choix n’attribuent aucun titulaire. Les protections sont vérifiées avant tout export.",
            "These choices do not assign a holder. Protection is verified before any export.")}</p>
          {lexicalScopes.map((scope, index) => <details key={scope.index}>
            <summary>{tr(`Groupe ${index + 1} : ${scope.members.length} occurrence(s)`, `Group ${index + 1}: ${scope.members.length} occurrence(s)`)}</summary>
            <ol>{scope.members.map(span => <li key={spanKey(span)}>
              <Excerpt text={draft.text} start={offsets.units[span.start]} end={offsets.units[span.end]} />
            </li>)}</ol>
            {!scope.canConfirm && !scope.canProtect ? <p role="status">{tr("Aucune action groupée autorisée. La protection reste obligatoire.",
              "No grouped action is allowed. Protection remains mandatory.")}</p> :
              <label>{tr(`Décision pour le groupe ${index + 1}`, `Choice for group ${index + 1}`)}{" "}
                <select disabled={busy} value={lexicalChoices.find(choice => choice.scope === scope.index)?.action ?? ""}
                  onChange={event => {
                    const action = event.currentTarget.value;
                    if (action !== "" && !(scope.canConfirm && (action === "given" || action === "surname"))
                      && !(scope.canProtect && action === "protect")) return;
                    saveMapEdit();
                    setLexicalChoices(current => [...current.filter(choice => choice.scope !== scope.index),
                      ...(action ? [{ scope: scope.index, action } as LexicalChoice] : [])].sort((a, b) => a.scope - b.scope));
                  }}>
                  <option value="">{tr("Ne pas trancher", "Leave unresolved")}</option>
                  {scope.canConfirm && <option value="given">{tr("Confirmer : prénom", "Confirm: given name")}</option>}
                  {scope.canConfirm && <option value="surname">{tr("Confirmer : nom", "Confirm: surname")}</option>}
                  {scope.canProtect && <option value="protect">{tr("Protéger sans attribuer", "Protect without assigning a holder")}</option>}
                </select>
              </label>}
          </details>)}
        </section>}

      </div>
    </div>

    <footer className="review-footer">
      <div className="review-frame">
        <ReviewError text={sourceChoice ? errorText : localError ? copy[localError] : aliasError ?? errorText} />
        {busy && <p className="review-meta" role="status">{exporting ? copy.exporting : copy.checking}</p>}
        {exportCancelled && <p className="review-meta" role="status">{copy.exportCancelled}</p>}
        {showIssue && <div className="feedback error" role="alert">
          <p>{replacementIssue ? copy.replacementConflict
            : conflict.issue === "reversal" ? copy.reversalConflict : copy.changedConflict}</p>
          {draft.pageStarts && <small>{copy.page(locateLine(draft.pageStarts, range.start))}</small>}
          <Excerpt text={draft.text} start={offsets.units[range.start]} end={offsets.units[range.end]} />
          {!issuePending && conflict.issue === "reversal" && <p>{copy.keepWarning}</p>}
          <div className="review-controls">
            {replacementIssue ? <>
              {issueAdded >= 0 && added[issueAdded].category !== "sensitive_data" &&
                <button type="button" className="button" disabled={busy} onClick={() => {
                  saveMapEdit();
                  setAdded(added.map((item, index) => index === issueAdded
                    ? { ...item, category: "sensitive_data" } : item));
                  setMapping(mapReanchor(mapping.filter(edit => !affected(edit.span))));
                  onResolveIssue();
                }}>{copy.protectConflict}</button>}
              {issuePending && <button type="button" className="button" disabled={busy}
                onClick={() => jumpTo(issuePending.index)}>{copy.jump}</button>}
            </> : <>
              {canSeparate && <button type="button" className="button" disabled={busy} onClick={separateIssue}>{copy.separate}</button>}
              <button type="button" className="button" disabled={busy} onClick={editIssue}>
                {issueAdded >= 0 ? copy.removeConflict : issuePending ? copy.jump : copy.keep}
              </button>
            </>}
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
