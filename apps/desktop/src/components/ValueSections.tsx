import { useState, type ReactNode } from "react";
import type { KeptValue, NameAction, NameMap, ReplacedValue } from "../types/workspace";

type Span = { start: number; end: number };

/** One standard question of the review, as the screen already knows it. */
export interface ValueQuestion extends Span {
  index: number;
  category: string;
  original: string;
  canKeep: boolean;
  answer?: "replace" | "keep";
}

const kinds: Record<ReplacedValue["kind"], readonly [string, string]> = {
  birth_date: ["Dates de naissance", "Birth dates"], date: ["Dates", "Dates"],
  case_number: ["Numéros d’affaire", "Case numbers"], street: ["Voies", "Streets"],
  postal_code: ["Codes postaux", "Postcodes"], place: ["Lieux", "Places"],
  department: ["Départements", "Departments"], department_code: ["Codes de département", "Department codes"],
  organization: ["Organismes", "Organizations"], cedex: ["CEDEX", "CEDEX"],
  address_line: ["Lignes d’adresse", "Address lines"], masked: ["Autres valeurs", "Other values"],
  person: ["Personnes", "People"], address: ["Adresses", "Addresses"],
};
export const keptReasons: Record<KeptValue["reason"], readonly [string, string]> = {
  model_birth_label: ["le modèle y voit une date de naissance, sans mot de naissance",
    "the model sees a birth date here, with no birth word"],
  not_a_birth_date: ["date rattachée à un autre événement ou sujet", "date of another event or subject"],
  temporal: ["date, durée ou âge", "date, duration or age"],
  ordinary_words: ["mots courants", "ordinary words"],
  public_number: ["numéro public", "public number"],
  geography: ["pays ou point cardinal", "country or cardinal point"],
  user_kept: ["votre choix", "your choice"],
};

/** The action of `kind` which names one of these occurrences. */
function actionAt(actions: NameAction[], kind: "keep_value" | "replace_kept", occurrences: Span[]) {
  return actions.find(action => action.action === kind
    && occurrences.some(span => span.start === action.start));
}

/** Questions about one same value are one line; every other one is its own. */
export function questionLines(questions: ValueQuestion[], groups: number[][]): ValueQuestion[][] {
  const byIndex = new Map(questions.map(question => [question.index, question]));
  const grouped = new Set(groups.flat());
  return [
    ...groups.map(group => group.flatMap(index => byIndex.get(index) ?? [])),
    ...questions.filter(question => !grouped.has(question.index)).map(question => [question]),
  ].filter(line => line.length > 0).sort((a, b) => a[0].start - b[0].start);
}

/**
 * What a names review asks, replaces and leaves in clear besides names. A choice
 * about a value is one native call through `onDecide`; an answer to a question
 * stays local until approval, like every other standard answer.
 */
export function ValueSections({ names, actions, questions, busy, english, error, categories, onAnswer, onDecide, excerpt }: {
  names: NameMap;
  actions: NameAction[];
  questions: ValueQuestion[];
  busy: boolean;
  english: boolean;
  error?: string | null;
  categories: Record<string, string>;
  onAnswer(indices: number[], answer: "replace" | "keep" | null): void;
  onDecide(actions: NameAction[]): void;
  excerpt(span: Span): ReactNode;
}) {
  const tr = (fr: string, en: string) => english ? en : fr;
  const pick = (pair: readonly [string, string]) => tr(pair[0], pair[1]);
  /** The occurrence each opened line shows. */
  const [shown, setShown] = useState<Record<string, number>>({});
  const replaced = names.replaced ?? [];
  const kept = names.kept ?? [];
  const lines = questionLines(questions, names.questionGroups ?? []);
  const open = lines.filter(line => line.some(question => !question.answer)).length;
  const birth = kept.filter(value => value.reason === "model_birth_label");
  const other = kept.filter(value => value.reason !== "model_birth_label");
  const without = (action: NameAction) => onDecide(actions.filter(earlier => earlier !== action));

  function value(key: string, text: string, occurrences: Span[]) {
    const at = shown[key];
    return <>
      <button type="button" className="text-button value-original"
        title={tr("Voir dans le texte, occurrence après occurrence", "Show in the text, one occurrence after another")}
        onClick={() => setShown({ ...shown, [key]: at === undefined ? 0 : (at + 1) % occurrences.length })}>{text}</button>
      {at !== undefined && occurrences[at] && <span className="value-excerpt">
        <small>{tr(`Occurrence ${at + 1} sur ${occurrences.length}`, `Occurrence ${at + 1} of ${occurrences.length}`)}</small>
        {excerpt(occurrences[at])}
      </span>}
    </>;
  }
  function question(line: ValueQuestion[]) {
    const [first] = line;
    const indices = line.map(item => item.index);
    const answer = line.every(item => item.answer === first.answer) ? first.answer : undefined;
    const choice = (kind: "replace" | "keep", label: string) => <button type="button" className="button" disabled={busy}
      aria-pressed={answer === kind} onClick={() => onAnswer(indices, answer === kind ? null : kind)}>{label}</button>;
    return <li key={indices.join("-")}>
      {value(`q${first.start}`, first.original, line)}{" "}
      <span>{categories[first.category] ?? first.category} · {line.length} occurrence(s)</span>{" "}
      {choice("replace", tr("Remplacer", "Replace"))}
      {line.every(item => item.canKeep) && choice("keep", tr("Laisser en clair", "Leave in clear"))}
    </li>;
  }
  function replacedRow(item: ReplacedValue) {
    const undo = actionAt(actions, "replace_kept", item.occurrences);
    return <li key={item.occurrences[0].start}>
      {value(`r${item.occurrences[0].start}`, item.original, item.occurrences)}
      {" → "}<strong>{item.replacement || tr("masque neutre", "neutral mask")}</strong>{" "}
      <span>{item.occurrences.length} occurrence(s)</span>{" "}
      {undo ? <button type="button" className="button" disabled={busy}
          onClick={() => without(undo)}>{tr("Rétablir", "Restore")}</button>
        : item.canKeep && <button type="button" className="button" disabled={busy}
          onClick={() => onDecide([...actions, { action: "keep_value", ...item.occurrences[0] }])}>
          {tr("Laisser en clair", "Leave in clear")}</button>}
    </li>;
  }
  function keptRow(item: KeptValue) {
    const undo = item.reason === "user_kept" ? actionAt(actions, "keep_value", item.occurrences) : undefined;
    return <li key={`${item.reason}:${item.occurrences[0].start}`}>
      {value(`k${item.occurrences[0].start}`, item.original, item.occurrences)}{" "}
      <span>{pick(keptReasons[item.reason])} · {item.occurrences.length} occurrence(s)</span>{" "}
      {undo && <button type="button" className="button" disabled={busy}
        onClick={() => without(undo)}>{tr("Rétablir", "Restore")}</button>}
      {item.canReplace && <button type="button" className="button" disabled={busy}
        onClick={() => onDecide([...actions, { action: "replace_kept", ...item.occurrences[0] }])}>
        {tr("Remplacer", "Replace")}</button>}
    </li>;
  }

  return <section className="review-frame review-meta names-map value-sections"
    aria-label={tr("Autres informations", "Other information")}>
    {error && <p role="alert" className="names-error">{error}</p>}
    <details open={open > 0}>
      <summary>{tr(`À vérifier (${open})`, `To check (${open})`)}</summary>
      {lines.length === 0 ? <p>{tr("Aucune question.", "No question.")}</p> : <ul>{lines.map(question)}</ul>}
    </details>
    <details>
      <summary>{tr(`Informations remplacées (${replaced.length})`, `Replaced information (${replaced.length})`)}</summary>
      {(Object.keys(kinds) as ReplacedValue["kind"][]).map(kind => {
        const items = replaced.filter(item => item.kind === kind);
        return items.length > 0 && <div key={kind}><h4>{pick(kinds[kind])}</h4><ul>{items.map(replacedRow)}</ul></div>;
      })}
    </details>
    <details open={birth.length > 0}>
      <summary>{tr(`Laissé en clair (${kept.length})`, `Left in clear (${kept.length})`)}</summary>
      {birth.length > 0 && <div role="group" aria-label={tr("Dates peut-être de naissance", "Possible birth dates")}>
        <h4>{tr("Dates peut-être de naissance", "Possible birth dates")}</h4><ul>{birth.map(keptRow)}</ul></div>}
      {other.length > 0 && <details>
        <summary>{tr(`Autres valeurs (${other.length})`, `Other values (${other.length})`)}</summary>
        <ul>{other.map(keptRow)}</ul>
      </details>}
    </details>
  </section>;
}
