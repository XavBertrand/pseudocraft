import { useState } from "react";
import type { NameAction, NameCandidate, NameEntry, NameMap } from "../types/workspace";

/** Candidates the model flagged first, then close spellings, then bare capitals. */
const rank: Record<NameCandidate["reason"], number> = {
  model_person_not_admitted: 0, near_variant: 1, capitalized_unknown: 2,
};

/**
 * Shown at once: what the model saw as a person, and spellings close to an
 * admitted name. Folded behind a button, never filtered out: unknown capitalized
 * words, and a word the model saw as a person which is a common word and not a
 * given name ("procureur", "juge"). A given name which is also a common word
 * ("Rose") stays visible.
 */
export function foldedByDefault(candidate: NameCandidate): boolean {
  return candidate.reason === "capitalized_unknown"
    || (candidate.reason === "model_person_not_admitted" && candidate.commonWord === true);
}

export function sortCandidates(candidates: NameCandidate[]): NameCandidate[] {
  return [...candidates].sort((a, b) => rank[a.reason] - rank[b.reason]
    || b.occurrences.length - a.occurrences.length || a.surface.localeCompare(b.surface));
}

const roles = {
  given: ["prénom", "given name"], surname: ["nom", "surname"], ambivalent: ["prénom ou nom", "given name or surname"],
} as const;
const reasons = {
  model_person_not_admitted: ["le modèle y voit une personne", "the model sees a person here"],
  near_variant: ["écrit presque comme un nom admis", "spelled almost like an admitted name"],
  capitalized_unknown: ["mot capitalisé inconnu", "unknown capitalized word"],
} as const;

/**
 * The name map of a names review. Every decision is sent with the whole list of
 * decisions made so far; the parent replaces the entire review with the single
 * reply, so nothing here is derived from a previous response.
 */
export function NamesMap({ names, actions, droppedDecisions, busy, english, error, onDecide }: {
  names: NameMap;
  actions: NameAction[];
  droppedDecisions: number;
  busy: boolean;
  english: boolean;
  error?: string | null;
  onDecide(actions: NameAction[]): void;
}) {
  const tr = (fr: string, en: string) => english ? en : fr;
  const pick = (pair: readonly [string, string]) => tr(pair[0], pair[1]);
  const [showAll, setShowAll] = useState(false);
  const [attaching, setAttaching] = useState<Record<string, string>>({});
  const byKey = new Map(names.names.map(entry => [entry.key, entry]));
  const label = (key: string) => byKey.get(key)?.original ?? key;
  const asking = names.names.filter(entry => entry.status === "ask");
  const bases = names.names.filter(entry => entry.attachedTo === undefined && !entry.added);
  // One decision per name: a new one replaces the earlier one, which the native
  // side would refuse to stack. A rejected name keeps no attachment to it.
  const subject = (action: NameAction) => action.action === "attach" ? action.variant
    : "key" in action ? action.key : undefined;
  const decide = (action: NameAction) => onDecide([...actions.filter(earlier => subject(action) === undefined
    || subject(earlier) !== subject(action)
      && !(action.action === "not_a_name" && earlier.action === "attach" && earlier.base === action.key)), action]);
  /** The value a choice was taken on, as one of the lists still shows it. */
  const valueAt = (start: number) => [...names.replaced ?? [], ...names.kept ?? []]
    .find(value => value.occurrences.some(span => span.start === start))?.original;
  const valueChoice = (start: number, fr: string, en: string) => {
    const value = valueAt(start);
    return value === undefined ? tr(fr, en) : tr(`« ${value} » : ${fr.toLowerCase()}`, `“${value}”: ${en.toLowerCase()}`);
  };
  const describe = (action: NameAction) => {
    switch (action.action) {
      case "is_name": return tr(`« ${label(action.key)} » est un nom`, `“${label(action.key)}” is a name`);
      case "not_a_name": return tr(`« ${label(action.key)} » n’est pas un nom`, `“${label(action.key)}” is not a name`);
      case "detach": return tr(`« ${label(action.key)} » détaché`, `“${label(action.key)}” detached`);
      case "attach": return tr(`« ${action.variant} » rattaché à « ${label(action.base)} »`,
        `“${action.variant}” attached to “${label(action.base)}”`);
      case "add_name": return tr("Nom ajouté dans le texte", "Name added in the text");
      case "keep_value": return valueChoice(action.start, "Laissé en clair", "Left in clear");
      case "replace_kept": return valueChoice(action.start, "Remplacé", "Replaced");
      case "declare_place": return valueChoice(action.start, "Déclaré comme lieu", "Declared a place");
      case "declare_organization": return valueChoice(action.start, "Déclaré comme organisme", "Declared an organization");
    }
  };
  const sorted = sortCandidates(names.candidates);
  const shown = sorted.filter(candidate => !foldedByDefault(candidate));
  const folded = sorted.filter(foldedByDefault);
  function gap(candidate: NameCandidate) {
        const base = attaching[candidate.key] ?? "";
        return <li key={`${candidate.key}:${candidate.reason}`}>
          <strong>{candidate.surface}</strong>{" "}
          <span>{pick(reasons[candidate.reason])}{candidate.near !== undefined && ` (« ${label(candidate.near)} »)`}
            {" · "}{candidate.occurrences.length} occurrence(s)</span>{" "}
          {(candidate.attach !== false || candidate.add) && <button type="button" className="button" disabled={busy}
            onClick={() => decide(candidate.attach === false ? { action: "add_name", ...candidate.add! }
              : { action: "is_name", key: candidate.key })}>{tr("C’est une personne", "It is a person")}</button>}{" "}
          <button type="button" className="button" disabled={busy}
            onClick={() => decide({ action: "declare_place", ...candidate.occurrences[0] })}>{tr("C’est un lieu", "It is a place")}</button>{" "}
          <button type="button" className="button" disabled={busy}
            onClick={() => decide({ action: "declare_organization", ...candidate.occurrences[0] })}>{tr("C’est un organisme", "It is an organization")}</button>
          {candidate.attach !== false && bases.length > 0 && <label>{" "}{tr("Rattacher à", "Attach to")}{" "}
            <select value={base} disabled={busy} aria-label={tr(`Rattacher « ${candidate.surface} » à`, `Attach “${candidate.surface}” to`)}
              onChange={event => setAttaching({ ...attaching, [candidate.key]: event.currentTarget.value })}>
              <option value="">—</option>
              {bases.map(entry => <option key={entry.key} value={entry.key}>{entry.original}</option>)}
            </select></label>}
          {base !== "" && <>{" "}<button type="button" className="button" disabled={busy}
            onClick={() => decide({ action: "attach", variant: candidate.key, base })}>{tr("Rattacher", "Attach")}</button>
            {candidate.near !== base && <small role="note" className="names-attach-note">{" "}{tr(
              `Ce mot ne ressemble pas à « ${label(base)} » : son pseudonyme sera celui de la base suivi d’un numéro, par exemple « ${byKey.get(base)?.pseudonym ?? "Base"}-2 ». Le numéro garde la restauration sans ambiguïté.`,
              `This word does not resemble “${label(base)}”: its pseudonym will be the base followed by a number, for example “${byKey.get(base)?.pseudonym ?? "Base"}-2”. The number keeps restoration unambiguous.`)}</small>}</>}
        </li>;
      }
  function row(entry: NameEntry) {
    const attached = entry.attachedTo !== undefined;
    return <tr key={entry.key} className={attached ? "names-attached" : undefined}>
      <td>{attached && <span aria-hidden="true">↳ </span>}{entry.original}{" → "}<strong>{entry.pseudonym}</strong></td>
      <td>{pick(roles[entry.role])}</td>
      <td>{entry.occurrences.length}</td>
      <td>{entry.status === "ask"
        ? <span className="names-ask">{tr("À confirmer", "To confirm")}</span>
        : attached
          ? entry.attachedAutomatically
            ? tr(`Rattaché automatiquement à « ${label(entry.attachedTo!)} »`, `Attached automatically to “${label(entry.attachedTo!)}”`)
            : tr(`Rattaché à « ${label(entry.attachedTo!)} »`, `Attached to “${label(entry.attachedTo!)}”`)
          : tr("Automatique", "Automatic")}</td>
      <td className="names-actions">
        {!entry.added && <>{entry.status === "ask" && <button type="button" className="button" disabled={busy}
          onClick={() => decide({ action: "is_name", key: entry.key })}>{tr("C’est un nom", "It is a name")}</button>}
        {attached && <button type="button" className="text-button" disabled={busy}
          onClick={() => decide({ action: "detach", key: entry.key })}>{tr("Détacher", "Detach")}</button>}
        <button type="button" className="text-button" disabled={busy}
          onClick={() => decide({ action: "not_a_name", key: entry.key })}>{tr("Pas un nom", "Not a name")}</button></>}
      </td>
    </tr>;
  }
  return <section className="review-frame review-meta names-map" aria-label={tr("Carte des noms", "Name map")}>
    <h2>{tr("Carte des noms", "Name map")}</h2>
    <p>{tr("Chaque nom reçoit un pseudonyme prévisualisé, identique partout où il apparaît. Tout est revérifié avant l’export.",
      "Each name gets a previewed pseudonym, identical wherever it appears. Everything is rechecked before export.")}</p>
    <p role="status" className={asking.length > 0 ? "names-ask" : undefined}>
      {asking.length > 0
        ? tr(`Noms à confirmer avant l’export : ${asking.length}`, `Names to confirm before export: ${asking.length}`)
        : tr("Aucun nom à confirmer.", "No name to confirm.")}
    </p>
    {droppedDecisions > 0 && <p role="status" className="names-dropped">
      {tr(`${droppedDecisions} réponse(s) à des questions standard ne s’appliquent plus et ont été abandonnées : la question a changé ou disparu. Elles ne sont jamais reportées ailleurs.`,
        `${droppedDecisions} answer(s) to standard questions no longer apply and were dropped: the question changed or vanished. They are never moved elsewhere.`)}</p>}
    {error && <p role="alert" className="names-error">{error}</p>}
    {names.names.length === 0 ? <p>{tr("Aucun nom détecté.", "No name detected.")}</p> : <table>
      <thead><tr>
        <th>{tr("Forme d’origine → pseudonyme", "Original form → pseudonym")}</th><th>{tr("Rôle", "Role")}</th>
        <th>{tr("Occurrences", "Occurrences")}</th><th>{tr("État", "Status")}</th><th>{tr("Décision", "Decision")}</th>
      </tr></thead>
      <tbody>{names.names.map(row)}</tbody>
    </table>}
    {actions.length > 0 && <div aria-label={tr("Décisions sur les noms", "Name decisions")}>
      <h3>{tr("Décisions", "Decisions")}</h3>
      <ol>{actions.map((action, index) => <li key={index}>{describe(action)}{" "}
        <button type="button" className="text-button" disabled={busy}
          onClick={() => onDecide(actions.filter((_, i) => i !== index))}>{tr("Annuler", "Undo")}</button></li>)}</ol>
    </div>}
    <h3>{tr("Manques possibles", "Possible gaps")}</h3>
    {names.candidates.length === 0 ? <p>{tr("Aucun mot capitalisé non admis.", "No unadmitted capitalized word.")}</p> : <>
      <p>{tr("Ces mots ne sont pas pseudonymisés. Rien n’est ajouté sans votre décision. Triés : d’abord ceux que le modèle voit comme des personnes, puis les graphies proches d’un nom, par fréquence.",
        "These words are not pseudonymized. Nothing is added without your decision. Sorted: first those the model sees as people, then close spellings, by frequency.")}</p>
      {shown.length === 0 && <p>{tr("Aucun mot à examiner d’emblée.", "No word to examine at first.")}</p>}
      <ul className="names-gaps">{shown.map(gap)}</ul>
      {folded.length > 0 && <>
        <button type="button" className="text-button" aria-expanded={showAll} onClick={() => setShowAll(!showAll)}>
          {showAll ? tr("Masquer les autres mots", "Hide the other words")
            : tr(`Voir les ${folded.length} autres mots`, `See the ${folded.length} other words`)}</button>
        {showAll && <ul className="names-gaps" aria-label={tr("Autres mots", "Other words")}>{folded.map(gap)}</ul>}</>}</>}
  </section>;
}
