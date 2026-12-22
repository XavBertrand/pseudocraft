import { groupEligibility, type GroupEligibility } from "./groupEligibility";
import { Fragment, createContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type PointerEvent as ReactPointerEvent } from "react";
import { Pencil, RotateCw, Pin, X, Plus, Ellipsis } from "lucide-react";
import { InlineIdentityProposal, type InlineProposalActions } from "./GroupedIdentityReview";
import type { GroupedReview, ManualSpan, MappingTarget } from "../types/workspace";

type Range = Pick<ManualSpan, "start" | "end">;
/** True for a decision card shown inside the pending actions, which then carry its id. */
export const NestedDecision = createContext(false);
export type NameCategory = "person" | "organization";
export type MapRow = {
  key: string; span: Range; category: ManualSpan["category"]; value: string;
  units: readonly [number, number]; page?: number;
  canExclude?: boolean;
  canRestore?: boolean;
  canRemove?: boolean;
  decision?: boolean;
  replacement?: string;
  exportState?: "active" | "pending" | "excluded" | "unavailable";
  replacementReason?: string;
  /** No decision owed by this row: its replacement waits for other answers. */
  awaiting?: boolean;
  canLink?: boolean;
  canReclassify?: boolean;
  canMergeFragments?: boolean;
  mergedFragments?: boolean;
  manual?: boolean;
  unassigned?: boolean;
  canMaskPending?: boolean;
  canExcludePending?: boolean;
  canReclassifyPending?: boolean;
  target?: MappingTarget; status: "automatic" | "confirmed" | "pending" | "excluded";
};
export type MapAlias = { target: MappingTarget; label: string; original?: string; category: ManualSpan["category"]; colorIndex?: number };
export function targetKey(target: MappingTarget) {
  return target.kind === "existing" ? `group-${target.group}` : `new-${target.anchor.start}:${target.anchor.end}`;
}

const colors = [
  "#2463a5", "#a3531a", "#147764", "#884a9c", "#916c11", "#a0405d", "#395a99",
  "#654a9e", "#326e3b", "#9d3c31", "#166d83", "#87521d", "#476130",
  "#a23773", "#425f80", "#5142a0", "#13745d", "#8d4770", "#7d5a28", "#3b7783",
];
export function identityColor({ target, colorIndex }: MapAlias) {
  const index = colorIndex ?? (target.kind === "existing" ? target.group : target.anchor.start);
  return colors[index % colors.length];
}
const rowHeight = 34;

export function IdentityMap({ rows, aliases, text, disabled, english, undo, redo, onUndo, onRedo,
  onLink, onExclude, onRestore, onAdd, onAddBatch, onOriginal, onAlias,
  focused, reveal, picked: externalPicked, setPicked: setExternalPicked, onFocusMention, onDecisions, onRemove, onDecision, decisionKey, decisionCard, showCompetingDecision, decisionAdvice, categoryLabels, onDetach, onReclassify, onMergeFragments, onCanonical, onRemoveAlias, neutralCount = 0, onMaskNeutral, onResolvePending, onReclassifyPending, proposals }: {
  proposals?: Omit<InlineProposalActions, "disabled" | "english"> & { groups: GroupedReview[]; assessment?: GroupEligibility };
  rows: MapRow[]; aliases: MapAlias[]; text: string; disabled: boolean; english: boolean;
  undo: boolean; redo: boolean; onUndo(): void; onRedo(): void;
  onLink(rows: MapRow[], target: MappingTarget): void;
  onExclude(row: MapRow): void;
  onRestore(row: MapRow): void;
  onAddBatch(hits: Range[], category: ManualSpan["category"]): void;
  focused?: string;
  reveal?: { key: string };
  picked?: Set<string>;
  setPicked?: React.Dispatch<React.SetStateAction<Set<string>>>;
  onRemoveAlias?(alias: MapAlias): void;
  neutralCount?: number;
  onMaskNeutral?(): void;
  onResolvePending?(rows: MapRow[], action: "mask" | "exclude"): void;
  onReclassifyPending?(rows: MapRow[], category: "person" | "organization" | "location"): void;
  onFocusMention(key: string, reveal?: boolean): void;
  onDecisions?(): void;
  onRemove?(row: MapRow): void;
  onDecision?(row: MapRow): void;
  decisionKey?: string;
  decisionCard?: ReactNode;
  showCompetingDecision?: boolean;
  decisionAdvice?: ReactNode;
  categoryLabels?: Readonly<Record<ManualSpan["category"], string>>;
  onAdd(value: string, category: ManualSpan["category"], start: number, end: number): void;
  onOriginal(): void;
  onAlias(alias: MapAlias, value?: string): void;
  onDetach?(rows: MapRow[]): void;
  onReclassify?(rows: MapRow[], category: ManualSpan["category"]): void;
  onMergeFragments?(rows: MapRow[]): void;
  onCanonical?(alias: MapAlias, value: string): void;
}) {
  const tr = (fr: string, en: string) => english ? en : fr;
  const [localPicked, setLocalPicked] = useState<Set<string>>(new Set());
  const picked = externalPicked ?? localPicked;
  const setPicked = setExternalPicked ?? setLocalPicked;
  const graph = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState<string>();
  const [pinned, setPinned] = useState<string>();
  const [highlight, setHighlight] = useState<string>();
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("all");
  const [query, setQuery] = useState("");
  const [adding, setAdding] = useState(false);
  const [newCategory, setNewCategory] = useState<ManualSpan["category"]>("person");
  const [limit, setLimit] = useState(60);
  const [dragging, setDragging] = useState<string>();
  const [dropTarget, setDropTarget] = useState<string>();
  const [identityDetails, setIdentityDetails] = useState<string>();
  const [groupProblem, setGroupProblem] = useState(false);
  const pointer = useRef<{ id: number; x: number; y: number; key: string; moved: boolean; rows: MapRow[]; origin: HTMLButtonElement } | undefined>(undefined);
  const skipClick = useRef(false);
  const [editing, setEditing] = useState<{ key: string; value: string; canonical?: boolean }>();
  const [choosingTarget, setChoosingTarget] = useState(false);
  const [pendingPickerKey, setPendingPickerKey] = useState<string>();
  const [targetSearch, setTargetSearch] = useState("");
  const [nextCategory, setNextCategory] = useState<ManualSpan["category"] | "">("");
  const [targetLimit, setTargetLimit] = useState(20);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [markedHits, setMarkedHits] = useState<Set<number>>(new Set());
  const [needsSelection, setNeedsSelection] = useState(false);
  const [excludedNotice, setExcludedNotice] = useState<string>();

  const lookup = useMemo(() => new Map(rows.map(row => [row.key, row])), [rows]);
  const isIdentity = (row: MapRow) => row.category === "person" || row.category === "organization";
  const selectable = (row: MapRow) => row.status !== "excluded" && (row.canLink ?? isIdentity(row));
  const selected = rows.filter(row => selectable(row) && picked.has(row.key));
  const destination = [...picked].reverse().map(key => lookup.get(key)).find(row => row && selectable(row));
  const sameCategory = destination && selected.every(row => row.category === destination.category);
  const directTarget = destination?.target;
  const needsTarget = sameCategory && !directTarget;
  const active = (pinned && lookup.get(pinned)) || (over && lookup.get(over))
    || (focused && lookup.get(focused)) || selected[0];
  const contextScroll = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (contextScroll.current) contextScroll.current.scrollTop = 0;
  }, [active?.key]);
  const [from, to] = active?.units ?? [0, 0];
  const precedingLine = from > 0 ? text.lastIndexOf("\n", from - 1) : -1;
  const previousLine = precedingLine > 0 ? text.lastIndexOf("\n", precedingLine - 1) : -1;
  const followingLine = text.indexOf("\n", to);
  const nextLine = followingLine >= 0 ? text.indexOf("\n", followingLine + 1) : -1;
  const before = text.slice(previousLine + 1, from);
  const after = text.slice(to, nextLine < 0 ? text.length : nextLine);
  const counts = new Map<string, number>();
  for (const row of rows) {
    if (!row.target) continue;
    const key = targetKey(row.target);
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const labels = new Map(aliases.map(alias => [targetKey(alias.target), alias]));
  const searchTerm = search.trim().toLowerCase();
  const visible = rows.filter(row =>
    row.key === decisionKey || (row.key === reveal?.key && row.status !== "excluded") || (
      (filter === "excluded" ? row.status === "excluded" : row.status !== "excluded")
      && (filter === "all" || filter === "excluded" || row.category === filter || row.status === filter
        || (filter === "manual" && row.manual) || (filter === "unassigned" && row.unassigned)
        || (filter === "decisions" && row.decision && row.status === "pending")
        || (filter === "other" && !isIdentity(row)))
      && [row.value, row.replacement, row.target && labels.get(targetKey(row.target))?.label,
        row.page === undefined ? undefined : String(row.page)]
        .some(value => value?.toLowerCase().includes(searchTerm))));
  // Each compatible span can contribute to the counter only once. If a
  // span belongs to competing proposals, do not compact it into either group.
  const proposalCandidates = new Map<string, GroupedReview[]>();
  const assessment = proposals?.assessment ?? groupEligibility(proposals?.groups ?? [],
    (span, kind) => proposals?.canUse(span, kind) ? undefined : "cannot_link");
  const actionableProposals = assessment.entries.filter(entry => entry.actionable);
  function keyOf(span: Range) { return span.start + ":" + span.end; }
  for (const { group, members } of actionableProposals) {
    for (const member of members) {
      const key = keyOf(member.span);
      const candidates = proposalCandidates.get(key) ?? [];
      candidates.push(group);
      proposalCandidates.set(key, candidates);
    }
  }
  const remainingIndividual = new Set(rows.filter(row => row.decision && row.status === "pending"
    && !proposalCandidates.has(row.key)).map(row => row.key)).size;

  function replacementFor(row: MapRow) {
    // When the caller supplies the export state, only its exact per-span
    // value is authoritative. Never fall back to a grouped alias spelling.
    if (row.exportState !== undefined) return row.exportState === "active" ? row.replacement : undefined;
    return row.replacement ?? (row.target && labels.get(targetKey(row.target))?.label);
  }
  function exportStateFor(row: MapRow) {
    if (row.status === "excluded" || row.exportState === "excluded") return "excluded";
    if (row.exportState !== undefined) {
      // A malformed/incomplete active result can't create an export arrow.
      return row.exportState === "active" && !row.replacement?.trim() ? "unavailable" : row.exportState;
    }
    if (replacementFor(row)) return "active";
    return row.status === "pending" ? "pending" : "unavailable";
  }
  function groupKeyFor(row: MapRow) {
    const candidates = proposalCandidates.get(row.key);
    if (!row.target && row.status === "pending" && candidates?.length === 1) {
      return "proposal-" + candidates[0].id;
    }
    return row.target && row.status !== "excluded" ? JSON.stringify([
      targetKey(row.target), exportStateFor(row),
    ]) : row.key;
  }
  const duplicates = new Map<string, MapRow[]>();
  for (const row of visible) {
    const association = row.target && row.status !== "excluded" ? groupKeyFor(row)
      : exportStateFor(row) === "active" ? JSON.stringify([row.category, replacementFor(row)]) : null;
    const proposalKey = groupKeyFor(row);
    const key = proposalKey.startsWith("proposal-") ? JSON.stringify([proposalKey, row.value])
      : association ? JSON.stringify([association, row.value, replacementFor(row)]) : row.key;
    const items = duplicates.get(key) ?? [];
    items.push(row);
    duplicates.set(key, items);
  }
  const compact = [...duplicates].flatMap(([key, group]) => {
    const opened = expanded.has(key) || group.some(row => (row.key === reveal?.key || row.key === decisionKey) && row !== group[0]);
    return (opened ? group : group.slice(0, 1)).map((row, i) => ({ row, key, count: i === 0 ? group.length : 1, opened }));
  });
  const grouped = new Map<string, typeof compact>();
  for (const entry of compact.filter(({ row }, index) => index < limit || row.key === decisionKey || row.key === reveal?.key)) {
    const key = groupKeyFor(entry.row);
    const group = grouped.get(key) ?? [];
    group.push(entry);
    grouped.set(key, group);
  }
  const visibleAnchors = new Map<string, string>();
  for (const members of duplicates.values()) {
    for (const row of members) {
      if (row.status !== "pending" || row.target) continue;
      const group = grouped.get(groupKeyFor(row));
      if (group?.length) visibleAnchors.set(row.key, group[0].row.key);
    }
  }
  const usableProposalIds = new Set(actionableProposals.map(({ group }) => group.id));
  const draftProposalKeys = new Set(actionableProposals.filter(entry => entry.group.draftTarget)
    .flatMap(entry => entry.members.map(member => keyOf(member.span))));
  const proposalsAtRow = new Map<string, GroupedReview[]>();
  for (const candidate of proposals?.groups ?? []) {
    // Retain the veto in diagnostics. Don't render another proposal below
    // the same occurrence when Rust offers an actionable replacement group.
    if (candidate.vetoes.includes("RetainedExplicitDraftAnchor")
      && candidate.members.some(member => draftProposalKeys.has(keyOf(member.span)))) continue;
    if (!candidate.vetoes.length && !usableProposalIds.has(candidate.id)) continue;
    const member = candidate.members.find(member => visibleAnchors.has(keyOf(member.span))
      && (candidate.vetoes.length > 0 || (!member.vetoes.length && Boolean(proposalCandidates.get(keyOf(member.span))?.includes(candidate)))));
    if (!member) continue;
    const anchor = visibleAnchors.get(keyOf(member.span))!;
    const at = proposalsAtRow.get(anchor) ?? [];
    at.push(candidate);
    proposalsAtRow.set(anchor, at);
  }
  useLayoutEffect(() => {
    if (!reveal) return;
    const row = Array.from(graph.current?.querySelectorAll<HTMLElement>("[data-mention-key]") ?? [])
      .find(node => node.dataset.mentionKey === reveal.key);
    row?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [reveal]);
  const synchronizedTarget = (focused && lookup.get(focused)?.target) || active?.target;
  const synchronizedHighlight = synchronizedTarget && targetKey(synchronizedTarget);
  const exactMatches = useMemo(() => {
    const matches: Range[] = [];
    const needle = query.trim();
    if (needle.length === 0 || needle.length > 200) return matches;
    const occupied = rows.map(row => row.units).sort((a, b) => a[0] - b[0]);
    let cursor = 0;
    for (let at = text.indexOf(needle); at >= 0 && matches.length < 50; at = text.indexOf(needle, at + needle.length)) {
      const end = at + needle.length;
      while (cursor < occupied.length && occupied[cursor][1] <= at) cursor++;
      const word = /[\p{L}\p{M}\p{N}]/u;
      const before = text.slice(Math.max(0, at - 2), at);
      const after = text.slice(end, end + 2);
      if (/[\p{L}\p{M}\p{N}]$/u.test(before) && word.test(needle[0])
        || /^[\p{L}\p{M}\p{N}]/u.test(after) && word.test(needle.at(-1)!)) continue;
      if (!(cursor < occupied.length && occupied[cursor][0] < end)) matches.push({start: at, end});
    }
    return matches;
  }, [text, query, rows]);
  const contextAlias = active?.target && labels.get(targetKey(active.target));
  const targets = useMemo(() => aliases.filter(alias => selected.length === 0
    || selected.every(row => row.category === alias.category)), [aliases, selected]);
  const targetMatches = targets.filter(alias => {
    const fold = (value: string) => value.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase();
    const query = fold(targetSearch.trim());
    return !query || [alias.original, alias.label].some(value => value && fold(value).includes(query));
  });
  const ordered = [...selected].sort((a, b) => a.units[0] - b.units[0]);
  const mayMerge = ordered.length > 1 && ordered.every((row, i) => row.canMergeFragments
    && row.category === ordered[0].category
    && (i === 0 || (0 <= row.units[0] - ordered[i - 1].units[1]
      && row.units[0] - ordered[i - 1].units[1] <= 16
      && /^[\p{Zs}'’\-‐‑–]*$/u.test(text.slice(ordered[i - 1].units[1], row.units[0])))));
  const mayReclassify = selected.length > 0 && selected.every(row => row.canReclassify);
  const identityLabel = (alias: MapAlias) => alias.original?.trim() || alias.label;

  function link(items: MapRow[], target: MappingTarget) {
    if (disabled || items.length === 0 || !items.every(selectable)) return;
    const alias = labels.get(targetKey(target));
    if (alias && !items.every(row => row.category === alias.category)) return;
    onLink(items, target);
    setPicked(new Set());
    setChoosingTarget(false);
    setPendingPickerKey(undefined);
    setGroupProblem(false);
  }

  function dragTarget(items: MapRow[], id?: string): MappingTarget | undefined {
    if (!id || !items.length || items.some(row => !selectable(row) || row.category !== items[0].category)) return;
    if (id === "new-identity") return { kind: "new", anchor: items[0].span };
    if (id.startsWith("alias/")) {
      const alias = labels.get(id.slice(6));
      return alias?.category === items[0].category ? alias.target : undefined;
    }
    const row = lookup.get(id);
    if (row?.category === items[0].category && row.target
      && (items.length > 1 || items[0].key !== row.key)) return row.target;
  }
  function dropRows(items: MapRow[], target: MappingTarget) {
    link(items.filter(row => !row.target || targetKey(row.target) !== targetKey(target)), target);
  }

  // Internal mapping gestures must not enter the native file-drop path.
  // These listeners use coordinates rather than HTML DataTransfer, which is
  // intercepted by Tauri's WebView2 file-drop handler on Windows.
  function beginPointer(event: ReactPointerEvent<HTMLButtonElement>, row: MapRow) {
    skipClick.current = false;
    if (disabled || !selectable(row) || event.button !== 0 || !event.isPrimary) return;
    const origin = event.currentTarget;
    // Cancel browser drag initiation while preserving a normal click/focus.
    event.preventDefault();
    origin.focus({ preventScroll: true });
    pointer.current = { id: event.pointerId, x: event.clientX, y: event.clientY,
      key: row.key, moved: false, rows: picked.has(row.key) ? selected : [row], origin };
  }
  useEffect(() => {
    const cancel = () => {
      if (!pointer.current) return;
      skipClick.current = pointer.current.moved;
      const { id, origin } = pointer.current;
      if (origin.hasPointerCapture?.(id)) origin.releasePointerCapture(id);
      pointer.current = undefined; setDragging(undefined); setDropTarget(undefined);
    };
    function hit(event: PointerEvent) {
      return document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-map-drop-key]")
        ?.dataset.mapDropKey;
    }
    function move(event: PointerEvent) {
      const gesture = pointer.current;
      if (!gesture || event.pointerId !== gesture.id) return;
      if (disabled || (event.pointerType === "mouse" && !(event.buttons & 1))) { cancel(); return; }
      if (!gesture.moved && Math.hypot(event.clientX - gesture.x, event.clientY - gesture.y) < 6) return;
      if (!gesture.moved) gesture.origin.setPointerCapture?.(event.pointerId);
      gesture.moved = true;
      event.preventDefault();
      setDragging(gesture.key);
      const id = hit(event);
      setDropTarget(dragTarget(gesture.rows, id) ? id : undefined);
    }
    function finish(event: PointerEvent) {
      const gesture = pointer.current;
      if (!gesture || event.pointerId !== gesture.id) return;
      cancel();
      if (!gesture.moved || disabled) return;
      const target = dragTarget(gesture.rows, hit(event));
      if (target) dropRows(gesture.rows, target);
    }
    function keydown(event: KeyboardEvent) { if (event.key === "Escape") cancel(); }
    window.addEventListener("pointermove", move, { passive: false });
    window.addEventListener("pointerup", finish);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", keydown);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", finish);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", keydown);
    };
  });

  function selectGroup(alias: MapAlias, firstKey?: string, toggle = false) {
    const key = targetKey(alias.target);
    if (firstKey) setOver(firstKey);
    const keys = rows.filter(row => selectable(row) && row.target && targetKey(row.target) === key).map(row => row.key);
    if (!toggle) setPicked(new Set(keys));
    else setPicked(previous => {
      const next = new Set(previous);
      const allSelected = keys.every(item => next.has(item));
      for (const item of keys) {
        if (allSelected) next.delete(item);
        else next.add(item);
      }
      return next;
    });
  }

  function resetEditIntent() {
    // Undo/redo restore the review, not a selection/search aimed at its
    // previous aliases. Start the next association from a fresh selection.
    setPicked(new Set());
    setChoosingTarget(false);
    setPendingPickerKey(undefined);
    setTargetSearch("");
    setTargetLimit(20);
    setEditing(undefined);
    setGroupProblem(false);
    setNeedsSelection(false);
    setExcludedNotice(undefined);
  }

  function chooseAnotherIdentity() {
    setChoosingTarget(!choosingTarget || pendingPickerKey !== undefined);
    setPendingPickerKey(undefined); setTargetSearch(""); setTargetLimit(20);
  }
  function destinationPicker() {
    return <div className="identity-target-picker">
      <label>{tr("Rechercher une identité", "Find an identity")} <input type="search" autoFocus value={targetSearch}
        onChange={event => { setTargetSearch(event.target.value); setTargetLimit(20); }} /></label>
      {targetMatches.length > 0 ? <ul>
        {targetMatches.slice(0, targetLimit).map(alias => <li key={targetKey(alias.target)}>
          <button type="button" className="button identity-picker-choice" disabled={disabled}
            onClick={() => link(selected, alias.target)}>
            <strong>{identityLabel(alias)}</strong>
            {alias.original?.trim() && alias.original.trim() !== alias.label && <span>{alias.label}</span>}
          </button>
        </li>)}
      </ul> : <p>{tr("Aucune identité compatible.", "No compatible identity.")}</p>}
      {targetMatches.length > targetLimit && <button type="button" className="button"
        onClick={() => setTargetLimit(targetLimit + 20)}>{tr("Afficher plus d’identités", "Show more identities")}</button>}
    </div>;
  }

  function aliasButton(alias: MapAlias, group: MapRow[], panel?: { id: string; label: string; category?: string }) {
    const key = targetKey(alias.target);
    const panelKey = panel?.id ?? key;
    const displayed = panel?.label ?? alias.label;
    const original = alias.original?.trim();
    const dragged = dragging ? lookup.get(dragging) : undefined;
    const dragRows = dragged && (picked.has(dragged.key) ? selected : [dragged]);
    const canDrop = !!dragRows?.every(row => row.category === alias.category && selectable(row));
    const editable = (counts.get(key) ?? 0) > 0;
    return <div key={panelKey} data-map-drop-key={`alias/${key}`} className={`identity-map-target ${dragging && canDrop ? "identity-drop-ready" : ""} ${dropTarget === panelKey || dropTarget === `alias/${key}` ? "identity-drop-active" : ""}`}
      style={{ "--identity-color": identityColor(alias) } as CSSProperties}
      onMouseEnter={() => setHighlight(key)} onMouseLeave={() => setHighlight(undefined)}
      onFocus={() => setHighlight(key)} onBlur={event => {
        if (!event.currentTarget.contains(event.relatedTarget)) setHighlight(undefined);
      }}
      onDragOver={event => {
        if (!disabled && canDrop) { event.preventDefault(); event.dataTransfer.dropEffect = "move"; setDropTarget(panelKey); }
      }}
      onDragLeave={event => {
        if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) setDropTarget(undefined);
      }}
      onDrop={event => {
        const row = lookup.get(event.dataTransfer.getData("text/x-pc-mention"));
        if (!row || disabled || !canDrop) return;
        event.preventDefault();
        dropRows(picked.has(row.key) ? selected : [row], alias.target);
        setDragging(undefined); setDropTarget(undefined);
      }}>
      {editing?.key === panelKey && !editing.canonical ? <form className="identity-alias-editor" onSubmit={event => {
        event.preventDefault();
        if (editing.value.trim()) {
          onAlias(alias, editing.value.trim());
          setEditing(undefined);
        }
      }}>
        <input aria-label={tr("Nouveau pseudonyme", "New pseudonym")} autoFocus value={editing.value} maxLength={100}
          onChange={event => setEditing({ ...editing, value: event.target.value })} />
        <button type="submit" className="text-button" disabled={disabled || !editing.value.trim()}>{tr("Valider", "Apply")}</button>
        <button type="button" className="text-button" onClick={() => setEditing(undefined)}>{tr("Annuler", "Cancel")}</button>
      </form> : <>
        <button type="button" className="identity-map-alias" disabled={disabled || (selected.length > 0 && !selected.every(row => row.category === alias.category))}
          title={original ? `${original} · ${displayed}` : displayed} onClick={() => {
            if (selected.length > 0) link(selected, alias.target);
            else if (group.length > 0) selectGroup(alias, group[0].key);
          }}><strong id={`identity-replacement-${panelKey}`}>{displayed}</strong></button>
        {editable && <div className="identity-alias-actions">
          <button type="button" className="identity-icon" disabled={disabled}
            aria-label={tr(`Modifier le pseudonyme : ${alias.label}`, `Edit pseudonym: ${alias.label}`)}
            title={tr("Modifier le pseudonyme", "Edit pseudonym")}
            onClick={() => setEditing({ key: panelKey, value: alias.target.kind === "replacement" ? alias.target.alias ?? "" : alias.target.kind === "new" ? "" : alias.label })}>
            <Pencil size={14} aria-hidden="true" />
          </button>
          <button type="button" className="identity-icon" disabled={disabled}
            aria-label={tr(`Générer un autre pseudonyme : ${alias.label}`, `Generate another pseudonym: ${alias.label}`)}
            title={tr("Générer un autre pseudonyme", "Generate another pseudonym")}
            onClick={() => onAlias(alias)}><RotateCw size={14} aria-hidden="true" /></button>
          {onRemoveAlias && <button type="button" className="identity-icon" disabled={disabled}
            aria-label={`${tr("Supprimer l’alias", "Remove alias")} : ${alias.label}`}
            title={tr("Dissocier toutes les mentions de cet alias", "Unassign every mention linked to this alias")}
            onClick={() => onRemoveAlias(alias)}><X size={14} aria-hidden="true" /></button>}
        </div>}
      </>}
    </div>;
  }

  return <section className="identity-map review-card" aria-label={tr("Carte des identités", "Identity map")}>
    <header className="identity-map-tools">
      <div className="review-controls" role="group" aria-label={tr("Accès aux décisions", "Decision navigation")}>
        <button type="button" className="button" aria-pressed={filter === "decisions"} onClick={() => {
          setFilter("decisions"); setSearch(""); setLimit(60); onDecisions?.();
        }}>{tr("À décider", "To decide")} ({rows.filter(row => row.decision && row.status === "pending").length})</button>
        <button type="button" className="button" aria-pressed={filter === "all"} onClick={() => {
          setFilter("all"); setSearch(""); setLimit(60);
        }}>{tr("Toutes les mentions", "All mentions")}</button>
      </div>
      <label>{tr("Rechercher une mention", "Find a mention")}<input type="search" value={search}
        onChange={event => { setSearch(event.target.value); setLimit(60); }} /></label>
      <label>{tr("Filtrer", "Filter")}<select value={filter} onChange={event => {
        setFilter(event.target.value); setLimit(60);
        if (event.target.value === "decisions") onDecisions?.();
      }}>
        <option value="all">{tr("Toutes les mentions", "All mentions")}</option>
        <option value="unassigned">{tr("Non associées", "Unassigned")}</option>
        <option value="manual">{tr("Ajoutées manuellement", "Manually added")}</option>
        <option value="decisions">{tr("Décisions à prendre", "Decisions to make")}</option>
        <option value="other">{tr("Autres données sensibles", "Other sensitive data")}</option>
        <option value="person">{tr("Personnes", "People")}</option>
        <option value="organization">{tr("Organisations", "Organizations")}</option>
        <option value="excluded">{tr("Écartées", "Excluded")}</option>
        {categoryLabels && Object.entries(categoryLabels).filter(([key]) => key !== "person" && key !== "organization")
          .map(([key, label]) => <option key={key} value={key}>{label}</option>)}
      </select></label>
      <div className="review-controls">
        <button type="button" className="button" disabled={disabled || !undo} onClick={() => { resetEditIntent(); onUndo(); }}>{tr("Annuler l’action", "Undo action")}</button>
        <button type="button" className="button" disabled={disabled || !redo} onClick={() => { resetEditIntent(); onRedo(); }}>{tr("Rétablir l’action", "Redo action")}</button>
        <button type="button" className="button" disabled={disabled} onClick={() => setAdding(!adding)}>{tr("Ajouter une mention", "Add a mention")}</button>
      </div>
    </header>
    {excludedNotice && lookup.get(excludedNotice)?.status === "excluded" && <p className="review-meta" role="status">
      {tr("Faux positif écarté : la mention restera en clair. Vous pouvez la réintégrer.", "False positive excluded: the mention will remain visible. You can restore it.")}
      {" "}<button type="button" className="text-button" disabled={disabled} onClick={() => {
        const row = lookup.get(excludedNotice);
        if (row?.canRestore) onRestore(row);
        setExcludedNotice(undefined);
      }}>{tr("Réintégrer", "Restore")}</button>
    </p>}
    {adding && <div className="identity-map-add">
      <label>{tr("Texte à retrouver", "Text to find")}<input value={query} maxLength={200} onChange={event => { setQuery(event.target.value); setMarkedHits(new Set()); }} /></label>
      <label>{tr("Type de mention", "Mention type")}<select value={newCategory} onChange={event => setNewCategory(event.target.value as ManualSpan["category"])}>
        {categoryLabels ? Object.entries(categoryLabels).map(([key, label]) => <option key={key} value={key}>{label}</option>)
          : <><option value="person">{tr("Personne", "Person")}</option><option value="organization">{tr("Organisation", "Organization")}</option></>}
      </select></label>
      <button type="button" className="button" onClick={onOriginal}>{tr("Sélectionner dans le texte original", "Select in the original text")}</button>
      {query.trim() && exactMatches.length === 0 && <p>{tr("Aucune occurrence libre trouvée.", "No available occurrence found.")}</p>}
      <ul className="identity-map-hits">{exactMatches.map(({start, end}) =>
        <li key={start}><input type="checkbox" checked={markedHits.has(start)} disabled={disabled}
          aria-label={`${tr("Sélectionner l’occurrence", "Select occurrence")} ${text.slice(Math.max(0, start - 24), end + 24)}`}
          onChange={event => {
            const next = new Set(markedHits);
            if (event.target.checked) next.add(start); else next.delete(start);
            setMarkedHits(next);
          }} /><button type="button" className="button" disabled={disabled} onClick={() => onAdd(text.slice(start, end), newCategory, start, end)}>
          {tr("Ajouter", "Add")} · {text.slice(Math.max(0, start - 24), start)}<mark>{text.slice(start, end)}</mark>{text.slice(end, end + 24)}
        </button></li>)}</ul>
      {markedHits.size > 0 && <button className="button" type="button" disabled={disabled} onClick={() => {
        onAddBatch(exactMatches.filter(hit => markedHits.has(hit.start)), newCategory);
        setMarkedHits(new Set());
      }}>{newCategory === "person" || newCategory === "organization"
        ? tr("Associer les occurrences sélectionnées à une nouvelle identité", "Link selected occurrences to a new identity")
        : tr("Ajouter les occurrences sélectionnées", "Add selected occurrences")}</button>}
    </div>}
    <div className="identity-map-context" style={{ "--identity-color": contextAlias ? identityColor(contextAlias) : undefined } as CSSProperties}>
      <div className="identity-context-heading">
        <h3>{tr("Contexte original", "Original context")}</h3>
        {active && <><small>{active.page === undefined ? "" : `Page ${active.page} · `}{rows.filter(row => row.value === active.value).length} {tr("occurrence(s)", "occurrence(s)")}</small>
          <button type="button" className="identity-icon" aria-pressed={pinned === active.key}
            aria-label={pinned === active.key ? tr("Désépingler", "Unpin") : tr("Épingler", "Pin")}
            onClick={() => setPinned(pinned === active.key ? undefined : active.key)}><Pin size={14} aria-hidden="true" /></button></>}
      </div>
      <div className="identity-context-scroll" ref={contextScroll} tabIndex={0}
        role="region" aria-label={tr("Extrait du document original", "Original document excerpt")}>
        {active ? <><p>{before}<mark>{active.value}</mark>{after}</p>
          {replacementFor(active) && <small>{tr("Remplacement exact", "Exact replacement")} : {replacementFor(active)}</small>}</>
          : <p>{tr("Survolez ou sélectionnez une mention.", "Hover over or select a mention.")}</p>}
      </div>
    </div>
    <p className="identity-map-totals" role="status">
      {rows.filter(row => exportStateFor(row) === "active").length} {tr("substitutions actives", "active replacements")} ·{" "}
      {rows.filter(row => row.unassigned).length} {tr("non associées", "unassigned")} ·{" "}
      {rows.filter(row => exportStateFor(row) === "excluded").length} {tr("écartées", "excluded")}
    </p>
    {neutralCount > 0 && <button type="button" className="button identity-neutral-batch" disabled={disabled}
      onClick={onMaskNeutral}>{tr("Masquer les identités ambiguës", "Mask ambiguous identities")} ({neutralCount})</button>}
    <div className="identity-map-labels"><strong>{tr("Mentions originales", "Original mentions")}</strong><span aria-hidden="true">→</span>
      <div className="identity-map-column-title">
        <strong>{tr("Substitutions à l’export", "Export replacements")}</strong>
        <button type="button" data-map-drop-key="new-identity" className={`button identity-new ${dragging ? "identity-drop-ready" : ""} ${dropTarget === "new-identity" ? "identity-drop-active" : ""}`}
          disabled={disabled}
          onClick={() => {
            if (!selected.length || !selected.every(item => item.category === selected[0].category)) { setNeedsSelection(true); return; }
            setNeedsSelection(false); link(selected, { kind: "new", anchor: selected[0].span });
          }}
          onDragOver={event => {
            if (!disabled && dragging) { event.preventDefault(); setDropTarget("new-identity"); }
          }} onDragLeave={() => setDropTarget(undefined)}
          onDrop={event => {
            event.preventDefault();
            const row = lookup.get(event.dataTransfer.getData("text/x-pc-mention"));
            const items = row && (picked.has(row.key) ? selected : [row]);
            if (items?.length && items.every(item => selectable(item) && item.category === items[0].category)) {
              link(items, { kind: "new", anchor: items[0].span }); setNeedsSelection(false);
            }
            setDragging(undefined); setDropTarget(undefined);
          }}><Plus size={14} aria-hidden="true" />{tr("Nouvelle identité", "New identity")}</button>
      </div>
    </div>
    <ul className="identity-export-legend" aria-label={tr("Légende des substitutions", "Replacement legend")}>
      <li><span data-export-state="active" aria-hidden="true" />{tr("Flèche pleine : remplacée", "Solid arrow: replaced")}</li>
      <li><span data-export-state="pending" aria-hidden="true" />{tr("Pointillés : décision attendue", "Dotted arrow: decision needed")}</li>
      <li><span data-export-state="excluded" aria-hidden="true" />{tr("Sans flèche : écartée ou non associée", "No arrow: excluded or unassigned")}</li>
      <li><span data-export-state="unavailable" aria-hidden="true" />{tr("Sans flèche : substitution indisponible", "No arrow: replacement unavailable")}</li>
    </ul>
    {needsSelection && <p role="status">{tr("Sélectionnez une ou plusieurs mentions du même type, ou glissez-les ici.", "Select mentions of the same type, or drag them here.")}</p>}
    {rows.some(selectable) && <small className="identity-selection-tip">
      {tr("Ctrl ou ⌘ + clic pour sélectionner plusieurs mentions.", "Ctrl or ⌘ + click to select several mentions.")}</small>}
    {selected.length > 0 && <div className="identity-selection-actions" role="group"
      aria-label={tr("Actions sur les mentions sélectionnées", "Selected mention actions")}>
      <strong role="status">{selected.length} {tr("sélectionnée(s)", "selected")}</strong>
      {selected.length > 1 && <span className="identity-group-destination">{tr("Destination", "Destination")} : {destination?.value}</span>}
      {selected.length > 1 && <button type="button" className="button" disabled={disabled}
        onClick={() => {
          if (!sameCategory || !directTarget) { setGroupProblem(true); return; }
          const sources = selected.filter(row => row.key !== destination?.key
            && (!row.target || targetKey(row.target) !== targetKey(directTarget)));
          if (sources.length) link(sources, directTarget);
        }}>{tr("Regrouper", "Group")}</button>}
      {groupProblem && !sameCategory && <small role="status">{tr(
        "Les catégories diffèrent. Corrigez la catégorie des mentions concernées avant de les regrouper.",
        "These categories differ. Correct the relevant mention categories before grouping.")}</small>}
      {groupProblem && needsTarget && destination && <>
        <small role="status">{tr("La destination n’a pas encore de pseudonyme.", "The destination does not have a pseudonym yet.")}</small>
        <button type="button" className="button" disabled={disabled}
          onClick={() => link(selected, { kind: "new", anchor: destination.span })}>
          {tr("Créer le pseudonyme de la destination", "Create the destination pseudonym")}</button>
      </>}
      <button type="button" className="button" aria-expanded={choosingTarget && pendingPickerKey === undefined}
        disabled={disabled || targets.length === 0} onClick={chooseAnotherIdentity}>{tr("Associer à une autre identité", "Link to another identity")}</button>
      {onDetach && <button type="button" className="button" disabled={disabled || !selected.every(row => row.target)}
        onClick={() => onDetach(selected)}>{tr("Dissocier", "Detach")}</button>}
      {onMergeFragments && <button type="button" className="button" disabled={disabled || !mayMerge}
        onClick={() => onMergeFragments(ordered)}>{tr("Fusionner les fragments", "Merge fragments")}</button>}
      {onReclassify && categoryLabels && <>
        <label>{tr("Changer la catégorie", "Change category")} <select value={nextCategory} disabled={disabled || !mayReclassify}
          onChange={event => setNextCategory(event.target.value as ManualSpan["category"] | "")}>
          <option value="">{tr("Choisir", "Choose")}</option>
          {(["person", "organization", "location", "address"] as const)
            .map(key => <option key={key} value={key}>{categoryLabels[key]}</option>)}
        </select></label>
        <button type="button" className="button" disabled={disabled || !mayReclassify || !nextCategory}
          onClick={() => { if (nextCategory) onReclassify(selected, nextCategory); }}>
          {tr("Appliquer la catégorie", "Apply category")}</button>
      </>}
      <button type="button" className="text-button" onClick={() => { setPicked(new Set()); setChoosingTarget(false); }}>
        {tr("Désélectionner", "Clear selection")}</button>
      {choosingTarget && pendingPickerKey === undefined && destinationPicker()}
    </div>}
    {actionableProposals.length > 0 && <small className="identity-proposal-counts" role="status">
      {actionableProposals.length} {actionableProposals.length === 1
        ? tr("groupe à vérifier", "proposal to review") : tr("groupes à vérifier", "proposals to review")} ·{" "}
      {proposalCandidates.size} {tr("mentions dans ces groupes", "mentions in those proposals")} ·{" "}
      {remainingIndividual} {tr("mentions sans groupe utilisable", "mentions without a usable group")}
    </small>}
    <div className="identity-map-graph" ref={graph}>
    {[...grouped].map(([key, group]) => {
      const first = group[0].row;
      const inlineGroups = proposalsAtRow.get(first.key) ?? [];
      const identityKey = first.target && targetKey(first.target);
      const alias = identityKey ? labels.get(identityKey) : undefined;
      const colorKey = identityKey ?? key;
      const lineEnd = (group.length * rowHeight) / 2;
      const exportState = exportStateFor(first);
      const replacementId = first.key;
      const category = categoryLabels?.[first.category] ?? first.category;
      const stateLabel = first.unassigned ? tr("Non associée", "Unassigned") : exportState === "excluded" ? tr("Reste en clair", "Remains visible")
        : exportState === "pending" ? first.awaiting ? tr("En attente", "Waiting") : tr("À décider", "Needs a decision")
          : exportState === "unavailable" ? tr("Aucune substitution disponible", "No replacement available")
            : tr("Substituée", "Replaced");
      const replacement = exportState === "active" ? replacementFor(first) : undefined;
      const label = replacement ? (alias?.label || replacement) : stateLabel;
      const showArrow = !first.unassigned && (exportState === "active" || exportState === "pending");
      return <Fragment key={first.key}><div data-export-state={exportState} data-identity-owner={identityKey}
        className={`identity-map-group ${(highlight ?? synchronizedHighlight) && (highlight ?? synchronizedHighlight) !== colorKey ? "identity-map-muted" : ""} ${alias ? "identity-linked" : ""}`}
        style={{ "--identity-color": alias ? identityColor(alias) : undefined } as CSSProperties}>
        <ul>{group.map(({ row, key: occurrenceGroup, count, opened }) => {
          const dragged = dragging && lookup.get(dragging);
          const moving = dragged ? picked.has(dragged.key) ? selected : [dragged] : [];
          const compatible = row.target && moving.length > 0 && (moving.length > 1 || moving[0].key !== row.key)
            && moving.every(item => item.category === row.category && selectable(item));
          return <li key={row.key} data-map-drop-key={row.key}
            className={`identity-map-row ${count > 1 ? "identity-row-folded" : ""} ${focused === row.key ? "identity-row-focused" : ""} ${selected.length > 1 && destination?.key === row.key ? "identity-row-destination" : ""} ${compatible ? "identity-drop-ready" : ""} ${dropTarget === row.key ? "identity-drop-active" : ""}`}
            onDragOver={event => {
              if (!compatible || disabled) return;
              event.preventDefault(); event.dataTransfer.dropEffect = "move"; setDropTarget(row.key);
            }}
            onDragLeave={event => {
              if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) setDropTarget(undefined);
            }}
            onDrop={event => {
              if (!compatible || !row.target || disabled || event.dataTransfer.getData("text/x-pc-mention") !== dragging) return;
              event.preventDefault(); dropRows(moving, row.target); setDragging(undefined); setDropTarget(undefined);
            }}>
          <button type="button" className="identity-map-mention" data-mention-key={row.key} aria-pressed={selectable(row) ? picked.has(row.key) : undefined} draggable={!disabled && selectable(row)}
            title={replacementFor(row) ? `${row.value} → ${replacementFor(row)}` : row.value} aria-describedby={`identity-replacement-${replacementId}`}
            aria-expanded={row.decision ? decisionKey === row.key : undefined}
            aria-controls={row.decision && decisionKey === row.key ? "review-inline-decision" : undefined}
            onPointerDown={event => beginPointer(event, row)}
            onDragStart={event => {
              if (pointer.current || disabled || !selectable(row)) { event.preventDefault(); return; }
              event.dataTransfer.setData("text/x-pc-mention", row.key);
              event.dataTransfer.effectAllowed = "move";
              setDragging(row.key);
            }}
            onDragEnd={() => { setDragging(undefined); setDropTarget(undefined); }}
            onMouseEnter={() => { setOver(row.key); setHighlight(colorKey); }}
            onMouseLeave={() => { setOver(undefined); setHighlight(undefined); }}
            onFocus={() => { setOver(row.key); setHighlight(colorKey); }}
            onBlur={event => { if (!event.currentTarget.closest("li")?.contains(event.relatedTarget)) setHighlight(undefined); }}
            onClick={(event) => {
              if (skipClick.current) { skipClick.current = false; return; }
              setOver(row.key); onFocusMention(row.key);
              if (disabled) return;
              const multi = event.ctrlKey || event.metaKey;
              if (!onResolvePending && row.decision && !multi) onDecision?.(row);
              if (selectable(row)) {
                setGroupProblem(false);
                const next = multi ? new Set(picked) : new Set<string>();
                if (!multi ? !(picked.size === 1 && picked.has(row.key)) : !next.has(row.key)) next.add(row.key);
                else next.delete(row.key);
                setPicked(next);
                if (next.size === 0) setChoosingTarget(false);
              }
            }}>
            <span>{row.value}</span>
            <small>{row.page !== undefined && `P. ${row.page} · `}{row.unassigned ? tr("Non associée", "Unassigned") : row.status === "pending" ? tr("En attente", "Pending")
              : row.status === "excluded" ? tr("Écartée", "Excluded")
              : row.status === "automatic" ? tr("Auto", "Auto") : tr("Confirmée", "Confirmed")}</small>
          </button>
          <div className="identity-row-menu">
            {alias && row === first && exportState === "active" && <button type="button" className="identity-icon"
              aria-expanded={identityDetails === row.key}
              aria-label={tr("Détails de l’identité", "Identity details")}
              title={tr("Sélection du groupe et détails de l’identité", "Group selection and identity details")}
              onClick={() => setIdentityDetails(identityDetails === row.key ? undefined : row.key)}><Ellipsis size={15} aria-hidden="true" /></button>}
            {count > 1 && <button type="button" className="identity-icon" aria-expanded={opened}
              aria-label={`${row.value} : ${count} ${tr("occurrences", "occurrences")}`}
              onClick={() => {
                const next = new Set(expanded);
                if (opened) next.delete(occurrenceGroup); else next.add(occurrenceGroup);
                setExpanded(next);
              }}>×{count}</button>}
            {row.canExclude && <button type="button" className="identity-icon identity-exclude" disabled={disabled}
              aria-label={`${tr("Écarter le faux positif", "Exclude false positive")} : ${row.value}`}
              title={tr("Faux positif : cette mention restera en clair.", "False positive: keep this mention visible.")}
              onClick={() => { onExclude(row); setExcludedNotice(row.key); }}><X size={15} aria-hidden="true" /></button>}
            {row.canRemove && <button type="button" className="identity-icon" disabled={disabled}
              aria-label={`${row.mergedFragments ? tr("Séparer les fragments", "Split fragments")
                : tr("Supprimer l’ajout", "Remove addition")} : ${row.value}`}
              onClick={() => onRemove?.(row)}><X size={15} aria-hidden="true" /></button>}
            {row.canRestore && <button type="button" className="identity-icon" disabled={disabled}
              aria-label={`${tr("Réintégrer", "Restore")} : ${row.value}`}
              onClick={() => onRestore(row)}><RotateCw size={15} aria-hidden="true" /></button>}
          </div>
        </li>;})}</ul>
        <div className="identity-map-connector" aria-hidden="true">
          {showArrow && <svg style={{ height: group.length * rowHeight }} viewBox={`0 0 100 ${group.length * rowHeight}`} preserveAspectRatio="none">
            {group.map(({row}, i) => <path key={row.key} d={`M 0 ${(i + .5) * rowHeight} C 44 ${(i + .5) * rowHeight}, 56 ${lineEnd}, 99 ${lineEnd}`} />)}
            <path className="identity-arrowhead" d={`M 92 ${lineEnd - 3} L 99 ${lineEnd} L 92 ${lineEnd + 3}`} />
          </svg>}
        </div>
        {alias && exportState !== "excluded" ? <div className="identity-map-result">
          {aliasButton(alias, group.map(entry => entry.row), { id: replacementId, label, category })}
          {first.replacementReason && <small className="identity-export-reason">{first.replacementReason}</small>}
        </div> : <div className="identity-field-replacement">
          <small>{category}{exportState === "active" && ` · ${stateLabel}`}</small>
          {onResolvePending && first.decision && first.status === "pending" && !first.unassigned
            ? <button type="button" className="identity-pending-trigger" id={`identity-replacement-${replacementId}`}
                data-decision-key={first.key} disabled={disabled} aria-expanded={decisionKey === first.key}
                aria-controls={decisionKey === first.key ? "review-inline-decision" : undefined}
                onClick={() => onDecision?.(first)}>{stateLabel}</button>
            : <strong id={`identity-replacement-${replacementId}`}>{label}</strong>}
          {proposals && inlineGroups.map(candidate =>
            <InlineIdentityProposal key={JSON.stringify([proposals.proposalRevision, candidate.id, candidate.draftTarget, candidate.members.map(member => [member.span, member.candidate, member.vetoes]), candidate.vetoes, candidate.explicitSelection])} group={candidate} {...proposals} eligibleMembers={assessment.entries.find(entry => entry.group === candidate)?.members}
              disabled={disabled} english={english} />)}
          {first.replacementReason && <small>{first.replacementReason}</small>}
        </div>}
      </div>
      {alias && identityDetails === first.key && <div className="identity-advanced" role="group"
        aria-label={tr("Détails avancés de l’identité", "Advanced identity details")}>
        <button type="button" className="text-button" disabled={disabled}
          aria-label={`${tr("Sélectionner le groupe", "Select group")} : ${identityLabel(alias)}`}
          onClick={event => { selectGroup(alias, first.key, event.ctrlKey || event.metaKey); setIdentityDetails(undefined); }}>
          {tr("Sélectionner le groupe", "Select group")}</button>
        {onCanonical && <button type="button" className="text-button" disabled={disabled}
          aria-label={`${tr("Renommer l’identité réelle", "Rename real identity")} : ${identityLabel(alias)}`}
          onClick={() => setEditing({ key: replacementId, value: alias.original ?? "", canonical: true })}>
          {tr("Renommer l’identité réelle", "Rename real identity")}</button>}
        {editing?.key === replacementId && editing.canonical && <form className="identity-alias-editor" onSubmit={event => {
          event.preventDefault();
          if (!editing.value.trim()) return;
          onCanonical?.(alias, editing.value.trim());
          setEditing(undefined); setIdentityDetails(undefined);
        }}>
          <input aria-label={tr("Nom réel de l’identité", "Real identity name")} autoFocus value={editing.value} maxLength={180}
            onChange={event => setEditing({ ...editing, value: event.target.value })} />
          <button type="submit" className="text-button" disabled={disabled || !editing.value.trim()}>{tr("Valider", "Apply")}</button>
          <button type="button" className="text-button" onClick={() => setEditing(undefined)}>{tr("Annuler", "Cancel")}</button>
        </form>}
      </div>}
      {group.some(({ row }) => row.key === decisionKey) && (() => {
        const row = group.find(({ row }) => row.key === decisionKey)!.row;
        if (!onResolvePending || !row.canLink || row.status !== "pending") return <>{decisionCard}{decisionAdvice}</>;
        const included = picked.has(row.key) ? selected : [row];
        const compatible = included.filter(item => item.decision && item.status === "pending" && item.category === row.category);
        const masked = compatible.filter(item => item.canMaskPending);
        const excluded = compatible.filter(item => item.canExcludePending);
        const recategorisable = compatible.filter(item => item.canReclassifyPending);
        const amount = (items: MapRow[]) => items.length > 1 ? ` (${items.length})` : "";
        function searchPending(items: MapRow[]) {
          setPicked(new Set(items.map(item => item.key)));
          setPendingPickerKey(row.key);
          setChoosingTarget(true); setTargetSearch(""); setTargetLimit(20);
        }
        return <div id="review-inline-decision" tabIndex={showCompetingDecision ? undefined : -1} className="identity-pending-actions review-controls"
          role="group" aria-label={tr("Décision pour cette mention", "Decision for this mention")}>
          {excluded.length > 0 && <button type="button" className="button" disabled={disabled}
            onClick={() => onResolvePending(excluded, "exclude")}>{tr("Écarter le faux positif", "Exclude false positive")}{amount(excluded)}</button>}
          <button type="button" className="button" disabled={disabled} onClick={() => searchPending(compatible)}>
            {tr("Associer à une identité existante", "Link to an existing identity")}{amount(compatible)}</button>
          <button type="button" className="button" disabled={disabled}
            onClick={() => link(compatible, { kind: "new", anchor: row.span })}>
            {tr("Créer une nouvelle identité", "Create a new identity")}{amount(compatible)}</button>
          {masked.length > 0 && <button type="button" className="button" disabled={disabled}
            onClick={() => onResolvePending(masked, "mask")}>{tr("Masquer sans attribuer d’identité", "Mask without assigning an identity")}{amount(masked)}</button>}
          {recategorisable.length > 0 && categoryLabels && onReclassifyPending && <label>
            {tr("Modifier la catégorie", "Change category")}{amount(recategorisable)}{" "}
            <select value="" disabled={disabled} onChange={event => {
              const value = event.target.value;
              if (value === "person" || value === "organization" || value === "location")
                onReclassifyPending(recategorisable, value);
            }}>
              <option value="">{tr("Choisir", "Choose")}</option>
              {(["person", "organization", "location"] as const).filter(category => category !== row.category)
                .map(category => <option key={category} value={category}>{categoryLabels[category]}</option>)}
            </select>
          </label>}
          {choosingTarget && pendingPickerKey === row.key && destinationPicker()}
          {showCompetingDecision && <NestedDecision.Provider value>{decisionCard}</NestedDecision.Provider>}
          {decisionAdvice}
        </div>;
      })()}</Fragment>;
    })}
    </div>
    {compact.length > limit && <button type="button" className="button" onClick={() => setLimit(limit + 60)}>{tr("Voir davantage", "Show more")} ({compact.length - limit})</button>}

  </section>;
}
