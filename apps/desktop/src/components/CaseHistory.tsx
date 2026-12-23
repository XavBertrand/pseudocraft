import { useState } from "react";
import { Clipboard, FileText, FolderOpen, Search } from "lucide-react";
import { messageFor } from "../lib/backend";
import type { DocumentRecord } from "../types/workspace";

const status = {
  pending: "Export interrompu",
  ready: "Export interrompu",
  attention: "Intervention nécessaire",
  aborted: "Export abandonné",
  published: "Exporté",
};

export const exportDate = new Intl.DateTimeFormat("fr-FR", { dateStyle: "medium", timeStyle: "short" });

export function publishedDocuments(documents: DocumentRecord[]) {
  // Reverse the input for an exact time tie and never mutate the dossier view.
  return documents.flatMap((entry) => entry.error === null && entry.state === "published" ? [entry] : [])
    .reverse().sort((a, b) => b.processedAt - a.processedAt);
}

type Published = ReturnType<typeof publishedDocuments>[number];

/** The copy of this list whose file holds this one's now, if any. */
function currentCopy(entry: DocumentRecord, documents: DocumentRecord[]) {
  if (entry.error !== null || entry.state !== "published" || !entry.replacedBy) return undefined;
  return documents.find((other) => other.id === entry.replacedBy && other.error === null)?.id;
}

/** Files written for this case, whatever the number of their versions. */
export function exportedFiles(documents: DocumentRecord[]) {
  return publishedDocuments(documents).filter((entry) => !currentCopy(entry, documents)).length;
}

export function exportName(path: string) {
  return path.split(/[\\/]/).at(-1) || path;
}

export function CaseHistory({ documents, disabled, checks, onAction, onReopen, onVisibility, onImport, importDisabled }: {
  documents: DocumentRecord[];
  disabled: boolean;
  checks: Record<string, string>;
  onAction: (action: "verify" | "reveal" | "copyFile", id: string) => void;
  onReopen?: (id: string) => void;
  onVisibility?: (id: string, hidden: boolean) => void;
  onImport: () => void;
  importDisabled: boolean;
}) {
  const [query, setQuery] = useState("");
  const published = publishedDocuments(documents);
  const latest = published[0]?.id;
  const versions = new Map<string, Published[]>();
  for (const entry of published) {
    const current = currentCopy(entry, documents);
    if (current) versions.set(current, [...versions.get(current) ?? [], entry]);
  }
  const cards = documents.filter((entry) => !currentCopy(entry, documents));
  const retired = (entry: DocumentRecord) => entry.error === null && entry.state === "published" && Boolean(entry.historyHidden);
  // A retired file takes its earlier versions with it.
  const hidden = published.filter((entry) => {
    const current = currentCopy(entry, documents);
    return retired(entry) && !(current && documents.some((other) => other.id === current && retired(other)));
  });
  const visible = cards.filter((entry) => !retired(entry));
  const searched = query.trim().toLocaleLowerCase("fr");
  const records = visible.filter((entry) => entry.error !== null || entry.state !== "published"
    || [entry, ...versions.get(entry.id) ?? []].some((one) => one.sourceName.toLocaleLowerCase("fr").includes(searched)));
  return <section className="document-panel history-panel" aria-labelledby="history">
    <div className="section-title"><h2 id="history">Documents prêts</h2>
      {visible.length > 0 && <label className="desk-search"><Search size={17} aria-hidden="true" />
        <input type="search" aria-label="Rechercher un document" placeholder="Rechercher un fichier…" value={query} onChange={(event) => setQuery(event.target.value)} />
      </label>}
    </div>
    <button type="button" className="button primary" disabled={disabled || importDisabled} onClick={onImport}>Nouveau document</button>
    {hidden.length > 0 && <details>
      <summary>Afficher les exports retirés ({hidden.length})</summary>
      <p>Les fichiers restent sur le disque et leurs correspondances restent disponibles dans « Retrouver les vrais noms ».</p>
      <ul className="case-history">
        {hidden.map((entry) => <li key={entry.id} className="result-card">
          <strong>{entry.sourceName}</strong>
          <p className="result-note">{exportDate.format(entry.processedAt)} · {exportName(entry.destinationPath)}
            {entry.id === latest && <> · Dernier export du dossier</>}</p>
          {onVisibility && <button type="button" className="button" disabled={disabled}
            onClick={() => onVisibility(entry.id, false)}>Réafficher dans l’historique</button>}
        </li>)}
      </ul>
    </details>}
    {!visible.length && <div className="history-empty"><FileText size={23} aria-hidden="true" />
      <p>{hidden.length ? "Aucun document affiché dans l’historique." : "Aucun document traité."}</p></div>}
    {visible.length > 0 && records.length === 0 && <p role="status">Aucun fichier ne correspond à la recherche.</p>}
    <ul className="case-history">
      {records.map((entry) => (
        <li key={entry.id} className="result-card">
          {entry.error !== null ? <>
            <strong>Intervention nécessaire</strong>
            <p>{messageFor(entry.error, "Impossible de lire cette opération.", true)}</p>
          </> : <>
            <div className="history-title">
              <strong><FileText size={18} aria-hidden="true" /> {entry.sourceName}</strong>
              <span className={`history-status ${entry.state}`}>{entry.id === latest ? "Dernier export du dossier" : status[entry.state]}</span>
            </div>
            <p className="result-note">{exportDate.format(entry.processedAt)} · {(entry.outputFormat ?? entry.format).toUpperCase()}
              {entry.state === "published" && <> · {exportName(entry.destinationPath)}</>}</p>
            {entry.state === "attention" && <p>La destination peut avoir changé ou le fichier temporaire n’a pas pu être vérifié. Cette opération est bloquée.</p>}
            {(entry.state === "pending" || entry.state === "ready") && <p>Utilisez la vérification des exports interrompus pour contrôler cette opération.</p>}
            {entry.state === "published" && onReopen && !entry.canEditMappings
              && <p className="result-note">{entry.reviewSnapshotTooLarge
                ? "Correction impossible : la revue de cette copie était trop volumineuse pour être conservée."
                : "Correction impossible : la revue de cette copie n’a pas été conservée."} La restauration reste disponible.</p>}
            {entry.readableSince && <p className="result-note" role="note">
              Des mots cachés depuis dans ce dossier restent lisibles dans cette copie : {entry.readableSince.join(", ")}.
              Utilisez « Corriger cette copie » pour les cacher.</p>}
            {entry.replaced && <p className="result-note">Remplacée par une copie plus récente au même emplacement. Sa restauration reste disponible.</p>}
            {entry.state === "published" && <div className="result-actions">
              {entry.canEditMappings && onReopen && <button type="button" className="button" disabled={disabled}
                onClick={() => onReopen(entry.id)}>{entry.namesReview ? "Corriger cette copie" : "Modifier les mappings"}</button>}
              {!entry.replaced && <>
                <button type="button" className="button" disabled={disabled} onClick={() => onAction("reveal", entry.id)}><FolderOpen size={16} aria-hidden="true" /> Ouvrir le dossier</button>
                <button type="button" className="button" disabled={disabled} onClick={() => onAction("copyFile", entry.id)}><Clipboard size={16} aria-hidden="true" /> Copier le fichier</button>
              </>}
              {onVisibility && <button type="button" className="button" disabled={disabled}
                title="Le fichier reste sur le disque et sa restauration reste disponible."
                onClick={() => onVisibility(entry.id, true)}>Retirer de l’historique</button>}
            </div>}
            <details>
              <summary>Informations de traitement</summary>
              <p className="export-path">{entry.destinationPath}</p>
              {entry.substitutions !== null && <p>{entry.substitutions} substitutions</p>}
              {entry.state === "published" && !entry.replaced && <button type="button" className="button" disabled={disabled}
                onClick={() => onAction("verify", entry.id)}>Vérifier le fichier</button>}

            </details>
            {checks[entry.id] && <p className="feedback" role="status">{checks[entry.id]}</p>}
            <PreviousVersions entries={(versions.get(entry.id) ?? []).filter((one) => !one.historyHidden)}
              disabled={disabled} onVisibility={onVisibility} />
          </>}
        </li>
      ))}
    </ul>
  </section>;
}

function PreviousVersions({ entries, disabled, onVisibility }: {
  entries: Published[];
  disabled: boolean;
  onVisibility?: (id: string, hidden: boolean) => void;
}) {
  if (!entries.length) return null;
  return <details>
    <summary>Versions précédentes ({entries.length})</summary>
    <ul className="case-history">
      {entries.map((entry) => <li key={entry.id}>
        <p className="result-note">{exportDate.format(entry.processedAt)} · {entry.sourceName}</p>
        {onVisibility && <button type="button" className="button" disabled={disabled}
          onClick={() => onVisibility(entry.id, true)}>Retirer de l’historique</button>}
      </li>)}
    </ul>
  </details>;
}
