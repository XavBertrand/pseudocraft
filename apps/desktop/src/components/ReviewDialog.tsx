import { useEffect, useMemo, useRef, useState } from "react";
import { categories, type ManualSpan, type ReviewDecision, type ReviewDraft, type ReviewEdits } from "../types/workspace";

type Range = Pick<ManualSpan, "start" | "end">;

function excerpt(text: string, start: number, end: number) {
  const left = Math.max(start - 90, text.lastIndexOf("\n", start - 1) + 1);
  const newline = text.indexOf("\n", end);
  const right = Math.min(end + 90, newline === -1 ? text.length : newline);
  return { before: text.slice(left, start), value: text.slice(start, end), after: text.slice(end, right) };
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

export function ReviewDialog({ draft, busy, error, conflict, context, onClose, onApprove }: {
  draft: ReviewDraft;
  busy: boolean;
  error: string | null;
  conflict: Range | null;
  context?: string;
  onClose(): void;
  onApprove(edits: ReviewEdits): void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const preview = useRef<HTMLPreElement>(null);
  const savedSelection = useRef<readonly [number, number] | null>(null);
  const [excluded, setExcluded] = useState<number[]>([]);
  const [added, setAdded] = useState<ManualSpan[]>([]);
  const [decisions, setDecisions] = useState<Record<number, ReviewDecision>>({});
  const [category, setCategory] = useState<ManualSpan["category"]>("person");
  const [localError, setLocalError] = useState("");
  const offsets = useMemo(() => positions(draft.text), [draft.text]);
  const omitted = new Set(excluded);
  const identifierReviews = draft.identifierReviews ?? [];
  const awaitingDecision = identifierReviews.some((_, index) => decisions[index] === undefined);
  const reviewed = identifierReviews.filter((_, index) => decisions[index] && decisions[index].action !== "keep");
  const conflictAdded = added.findIndex((item) => item.start === conflict?.start && item.end === conflict.end);
  const conflictAutomatic = draft.entities.find((item) => item.start === conflict?.start && item.end === conflict.end && !omitted.has(item.index));
  const conflictExcerpt = conflict && (conflictAdded >= 0 || conflictAutomatic) ? excerpt(draft.text, offsets.units[conflict.start], offsets.units[conflict.end]) : null;
  const active = [...draft.entities.filter(({ index }) => !omitted.has(index)), ...reviewed, ...added]
    .sort((a, b) => a.start - b.start);
  let cursor = 0;
  const segments = active.map((span) => {
    const start = offsets.units[span.start];
    const end = offsets.units[span.end];
    const preceding = draft.text.slice(cursor, start);
    cursor = end;
    return { preceding, value: draft.text.slice(start, end), ...span };
  });

  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);

  function addSelection() {
    const selection = selectedUnits(preview.current!) ?? savedSelection.current;
    if (!selection) {
      setLocalError("Sélectionnez d’abord un passage dans le texte original.");
      return;
    }
    const [first, last] = selection;
    const value = draft.text.slice(first, last);
    const start = offsets.bytes[first] - 1;
    const end = offsets.bytes[last] - 1;
    if (start < 0 || end <= start || value.trim() !== value || [...active, ...identifierReviews].some((item) => item.start < end && start < item.end)) {
      setLocalError("Sélectionnez un passage complet, sans espace aux extrémités ni chevauchement.");
      return;
    }
    setAdded([...added, { start, end, category }]);
    setLocalError("");
    savedSelection.current = null;
    window.getSelection()?.removeAllRanges();
  }

  function changeExclusion(index: number, keep: boolean) {
    const entity = draft.entities.find((item) => item.index === index)!;
    if (keep && [...added, ...reviewed].some((item) => item.start < entity.end && entity.start < item.end)) {
      setLocalError("Résolvez d’abord la substitution qui chevauche ce passage.");
      return;
    }
    savedSelection.current = null;
    window.getSelection()?.removeAllRanges();
    setExcluded(keep ? excluded.filter((item) => item !== index) : [...excluded, index]);
    setLocalError("");
  }

  function chooseIdentifier(span: ManualSpan, index: number, decision?: ReviewDecision) {
    if (decision && decision.action !== "keep" && active.some((item) =>
      item !== span && item.start < span.end && span.start < item.end)) {
      setLocalError("Résolvez d’abord la substitution qui chevauche cet identifiant.");
      return;
    }
    const next = { ...decisions };
    if (!decision) delete next[index];
    else next[index] = decision;
    setDecisions(next);
    setLocalError("");
  }

  return (
    <dialog ref={dialog} className="review-dialog" aria-labelledby="review-title"
      onCancel={(event) => { event.preventDefault(); if (!busy) onClose(); }}>
      <h2 id="review-title">Vérifier les substitutions</h2>
      <p className="review-filename">{context && `${context} · `}{draft.filename}</p>
      <p>Vérifiez tout le document. Même après cette revue, des informations sensibles peuvent subsister.</p>
      <pre ref={preview} className="review-preview" aria-label="Texte original" tabIndex={0}
        onMouseUp={() => { savedSelection.current = selectedUnits(preview.current!); }}
        onKeyUp={() => { savedSelection.current = selectedUnits(preview.current!); }}>
        {segments.map((segment) => <span key={segment.start}>{segment.preceding}
          <mark title={categories[segment.category]}>{segment.value}</mark></span>)}
        {draft.text.slice(cursor)}
      </pre>
      <div className="review-add">
        <label>Catégorie du passage sélectionné <select value={category} disabled={busy}
          onChange={(event) => setCategory(event.target.value as ManualSpan["category"])}>
          {Object.entries(categories).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
        </select></label>
        <button type="button" className="button" disabled={busy}
          onMouseDown={(event) => event.preventDefault()} onClick={addSelection}>Ajouter la sélection</button>
      </div>
      {identifierReviews.length > 0 && <fieldset>
        <legend>Passages à vérifier</legend>
        <p>Choisissez de substituer ou de conserver chaque valeur signalée.</p>
        <ul className="review-list">
          {identifierReviews.map((entity, index) => {
            const snippet = excerpt(draft.text, offsets.units[entity.start], offsets.units[entity.end]);
            const decision = decisions[index];
            const name = entity.reason !== "identifier";
            return <li key={entity.start}>
            <label>
              <span><strong>{categories[entity.category]}</strong> · {snippet.value}</span>
              <select disabled={busy} value={decision?.action === "link" ? String(decision.candidate) : decision?.action ?? ""}
                onChange={(event) => {
                  const value = event.target.value;
                  if (value === "substitute" || value === "keep" || value === "separate") chooseIdentifier(entity, index, { action: value });
                  else chooseIdentifier(entity, index, value ? { action: "link", candidate: Number(value) } : undefined);
                }}>
                <option value="">Choisir une action</option>
                {!name && <option value="substitute">Substituer</option>}
                {entity.candidates.map((candidate, i) => <option key={candidate.id} value={i}>
                  Associer à {candidate.original} → {candidate.pseudonym}{candidate.saved ? " (dossier)" : ""}
                </option>)}
                {name && <option value="separate">Créer une identité distincte</option>}
                <option value="keep">Conserver le texte</option>
              </select>
            </label>
            {name && <p className="result-note">{entity.reason === "identity_conflict" ? "Identités en conflit pour ce passage." : "Identité à confirmer pour ce passage."}</p>}
            <p className="review-excerpt">{snippet.before}<mark>{snippet.value}</mark>{snippet.after}</p>
            {decision?.action === "keep" && <p className="feedback error">Ce texte sera visible tel quel dans le fichier exporté.</p>}
          </li>;
          })}
        </ul>
      </fieldset>}
      <ul className="review-list" aria-label="Passages à substituer">
        {draft.entities.map((entity) => <li key={entity.index}>
          <label><input type="checkbox" checked={!omitted.has(entity.index)} disabled={busy}
            onChange={(event) => changeExclusion(entity.index, event.target.checked)} />
            <span><strong>{categories[entity.category]}</strong> · {draft.text.slice(offsets.units[entity.start], offsets.units[entity.end])}</span>
          </label>
        </li>)}
        {added.map((entity, index) => <li key={entity.start}>
          <span><strong>{categories[entity.category]}</strong> · {draft.text.slice(offsets.units[entity.start], offsets.units[entity.end])}</span>
          <button type="button" className="button" disabled={busy}
            onClick={() => { setAdded(added.filter((_, item) => item !== index)); setLocalError(""); }}>Retirer cet ajout</button>
        </li>)}
      </ul>
      {(localError || error) && <p className="feedback error" role="alert">{localError || error}</p>}
      {conflictExcerpt && <div className="feedback error" role="alert">
        <p>Cette substitution contredit une identité déjà utilisée. Ce texte restera visible si vous retirez la substitution.</p>
        <p>{conflictExcerpt.before}<mark>{conflictExcerpt.value}</mark>{conflictExcerpt.after}</p>
        <button type="button" className="button" disabled={busy} onClick={() => {
          if (conflictAdded >= 0) setAdded(added.filter((_, index) => index !== conflictAdded));
          else if (conflictAutomatic) changeExclusion(conflictAutomatic.index, false);
        }}>{conflictAdded >= 0 ? "Retirer cet ajout en conflit" : "Conserver ce texte"}</button>
      </div>}
      {active.length === 0 && <p>Ajoutez ou conservez au moins une substitution pour continuer.</p>}
      <div className="review-actions">
        <button type="button" className="button" disabled={busy} onClick={onClose}>Annuler la revue</button>
        <button type="button" className="button primary" disabled={busy || active.length === 0 || awaitingDecision}
          onClick={() => onApprove({
            excluded, added,
            ...(identifierReviews.length > 0 && { decisions: identifierReviews.map((_, index) => decisions[index]) }),
          })}>{busy ? "Vérification en cours…" : "Confirmer les substitutions"}</button>
      </div>
    </dialog>
  );
}
