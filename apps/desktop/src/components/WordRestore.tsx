import { useState } from "react";
import { AlertTriangle, FileUp, FolderOpen } from "lucide-react";
import { messageFor } from "../lib/backend";
import type { WordAnswer, WordLeft, WordResult, WordSaved } from "../types/workspace";

/** Both calls answer nothing when the user gives up or the screen is busy. */
export interface WordActions {
  pick(): Promise<WordResult | null>;
  save(token: number, answers: WordAnswer[]): Promise<WordSaved | null>;
  reveal(token: number): Promise<void>;
}

const times = (count: number) => count === 1 ? "1 fois" : `${count} fois`;

const LEFT: Record<WordLeft["kind"], (count: number) => string> = {
  image: (n) => n === 1 ? "Une image n’a pas été modifiée. Vérifiez ce qu’elle montre."
    : `${n} images n’ont pas été modifiées. Vérifiez ce qu’elles montrent.`,
  embedded_object: () => "Un objet inséré dans le document contient un nom de remplacement. Il n’a pas été modifié.",
  chart_workbook: () => "Les données d’un graphique contiennent un nom de remplacement. Elles n’ont pas été modifiées.",
  unread_part: () => "Une partie du document contient un nom de remplacement et n’a pas été modifiée.",
  signature: () => "Ce document est signé : la signature ne sera plus valable.",
};

function leftovers({ conflicts }: WordSaved) {
  const notes: string[] = [];
  if (conflicts > 0) notes.push(conflicts === 1
    ? "Un passage dont les modifications suivies se contredisent n’a pas été changé."
    : `${conflicts} passages dont les modifications suivies se contredisent n’ont pas été changés.`);
  return notes;
}

export function WordRestore({ actions, result, onResult, disabled }: {
  actions: WordActions;
  result: WordResult | null;
  onResult(result: WordResult): void;
  disabled: boolean;
}) {
  const [failed, setFailed] = useState<string | null>(null);

  async function pick() {
    setFailed(null);
    try {
      const picked = await actions.pick();
      if (picked) onResult(picked);
    } catch (error) {
      setFailed(messageFor(error, "Impossible de lire ce document.", true));
    }
  }

  return <div className="word-restore">
    <div className="word-choose">
      <button type="button" className="button" disabled={disabled} onClick={() => void pick()}>
        <FileUp size={17} aria-hidden="true" /> Choisir un document Word
      </button>
      <span>ou déposez-le ici</span>
    </div>
    {failed && <p className="feedback error" role="alert">{failed}</p>}
    {/* A new document starts without the answers of the previous one. */}
    {result && <Result key={result.token} actions={actions} result={result} disabled={disabled} />}
  </div>;
}

function Result({ actions, result, disabled }: { actions: WordActions; result: WordResult; disabled: boolean }) {
  const [answers, setAnswers] = useState<Record<number, number | "keep">>({});
  const [saved, setSaved] = useState<WordSaved | null>(null);
  const [notice, setNotice] = useState<{ text: string; error?: boolean } | null>(null);
  const { values, doubts, untreated } = result;
  const { remaining } = saved ?? result;
  const empty = !values.length && !doubts.length && !result.remaining.length && !result.conflicts;
  const unanswered = doubts.filter((doubt) => answers[doubt.id] === undefined).length;
  const restored = values.reduce((sum, { count }) => sum + count, 0);
  const notes = [...untreated.map(({ kind, count }) => LEFT[kind](count)), ...leftovers(saved ?? result)];

  function answer(id: number, choice: number | "keep") {
    setAnswers((current) => ({ ...current, [id]: choice }));
    setSaved(null);
    setNotice(null);
  }

  function replaceAll() {
    setAnswers((current) => ({
      ...current,
      ...Object.fromEntries(doubts.filter(({ choices }) => choices.length === 1).map(({ id }) => [id, 0])),
    }));
    setSaved(null);
    setNotice(null);
  }

  async function save() {
    setNotice(null);
    try {
      const chosen = Object.entries(answers).flatMap(([id, choice]) =>
        choice === "keep" ? [] : [{ id: Number(id), choice }]);
      const done = await actions.save(result.token, chosen);
      if (done) {
        setSaved(done);
        setNotice({ text: "Document enregistré." });
      }
    } catch (error) {
      setSaved(null);
      setNotice({ text: messageFor(error, "Le document n’a pas pu être enregistré.", true), error: true });
    }
  }

  async function reveal() {
    try {
      await actions.reveal(result.token);
    } catch (error) {
      setNotice({ text: messageFor(error, "Impossible d’ouvrir le dossier.", true), error: true });
    }
  }

  return <section className="word-result" aria-label={`Résultat pour ${result.name}`}>
    <h3>{result.name}</h3>
    {empty ? <p role="status">Aucun nom de ce dossier dans ce document. Est-ce le bon dossier ?</p> : <>
      <p className="word-warning"><AlertTriangle size={16} aria-hidden="true" />
        Ce document contient les vrais noms : ne le donnez pas à une IA.</p>
      <details>
        <summary>Rétabli ({restored})</summary>
        <ul>{values.map(({ value, count }) => <li key={value}><strong>{value}</strong> — {times(count)}</li>)}</ul>
      </details>
    </>}
    {doubts.length > 0 && <div className="word-doubts">
      <h4>À vérifier ({doubts.length})</h4>
      {doubts.some(({ choices }) => choices.length === 1) &&
        <button type="button" className="button" disabled={disabled} onClick={replaceAll}>
          {doubts.every(({ choices }) => choices.length === 1) ? "Tout remplacer" : "Tout remplacer, sauf les choix multiples"}
        </button>}
      <ol>{doubts.map((doubt) => <li key={doubt.id}>
        <fieldset disabled={disabled}>
          <legend>{doubt.before}<mark>{doubt.written}</mark>{doubt.after}</legend>
          {doubt.links.map(([fake, real]) => <p className="word-link" key={`${fake}\n${real}`}>
            Dans ce dossier, <strong>{fake}</strong> remplace <strong>{real}</strong>.
          </p>)}
          {doubt.choices.length === 1 && <p>Valeur proposée : <strong>{doubt.choices[0]}</strong></p>}
          {doubt.choices.map((choice, index) => <label key={index}>
            <input type="radio" name={`doubt-${result.token}-${doubt.id}`} checked={answers[doubt.id] === index}
              onChange={() => answer(doubt.id, index)} />
            {doubt.choices.length === 1 ? "Remplacer" : <>Remplacer par <strong>{choice}</strong></>}
          </label>)}
          <label>
            <input type="radio" name={`doubt-${result.token}-${doubt.id}`} checked={answers[doubt.id] === "keep"}
              onChange={() => answer(doubt.id, "keep")} />
            Laisser
          </label>
        </fieldset>
      </li>)}</ol>
      {unanswered > 0 && <p role="status">{unanswered === 1 ? "1 passage sans réponse restera tel quel."
        : `${unanswered} passages sans réponse resteront tels quels.`}</p>}
    </div>}
    {(notes.length > 0 || remaining.length > 0) && <div className="word-left">
      <h4>Non traité</h4>
      <ul>
        {remaining.map(({ before, written, after }, index) => <li key={index}>
          Nom de remplacement encore présent : « {before}<mark>{written}</mark>{after} »
        </li>)}
        {notes.map((note) => <li key={note}>{note}</li>)}
      </ul>
    </div>}
    {(values.length > 0 || doubts.length > 0) && <div className="copy-row">
      {notice && <p className={notice.error ? "feedback error" : "feedback"} role={notice.error ? "alert" : "status"}>{notice.text}</p>}
      {saved && <button type="button" className="button" disabled={disabled} onClick={() => void reveal()}>
        <FolderOpen size={17} aria-hidden="true" /> Ouvrir le dossier
      </button>}
      <button type="button" className="button primary" disabled={disabled} onClick={() => void save()}>
        Enregistrer le document
      </button>
    </div>}
  </section>;
}
