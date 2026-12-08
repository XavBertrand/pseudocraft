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

export function CaseHistory({ documents, disabled, checks, onAction, onRestore, onReopen, onImport, importDisabled }: {
  documents: DocumentRecord[];
  disabled: boolean;
  checks: Record<string, string>;
  onAction: (action: "verify" | "reveal" | "copyFile", id: string) => void;
  onRestore: (id: string) => void;
  onReopen?: (id: string) => void;
  onImport: () => void;
  importDisabled: boolean;
}) {
  const [query, setQuery] = useState("");
  const records = documents.filter((entry) => entry.error !== null || entry.state !== "published"
    || entry.sourceName.toLocaleLowerCase("fr").includes(query.trim().toLocaleLowerCase("fr")));
  return <section className="document-panel history-panel" aria-labelledby="history">
    <p className="eyebrow">02 / Retrouver les exports</p>
    <div className="section-title"><h2 id="history">Historique des documents</h2>
      {documents.length > 0 && <label className="desk-search"><Search size={17} aria-hidden="true" />
        <input type="search" aria-label="Rechercher un document" placeholder="Rechercher un fichier…" value={query} onChange={(event) => setQuery(event.target.value)} />
      </label>}
    </div>
    <p className="panel-lead">Retrouvez les copies exportées et restaurez une réponse avec le dictionnaire utilisé pour un document précis.</p>
    <button type="button" className="button" disabled={disabled || importDisabled} onClick={onImport}>Nouveau document</button>
    {!documents.length && <div className="history-empty"><FileText size={23} aria-hidden="true" /><p>Aucun document traité.</p></div>}
    {documents.length > 0 && records.length === 0 && <p role="status">Aucun fichier ne correspond à la recherche.</p>}
    <ul className="case-history">
      {records.map((entry) => (
        <li key={entry.id} className="result-card">
          {entry.error !== null ? <>
            <strong>Intervention nécessaire</strong>
            <p>{messageFor(entry.error, "Impossible de lire cette opération.", true)}</p>
          </> : <>
            <div className="history-title">
              <strong><FileText size={18} aria-hidden="true" /> {entry.sourceName}</strong>
              <span className={`history-status ${entry.state}`}>{status[entry.state]}</span>
            </div>
            <p className="result-note">{exportDate.format(entry.processedAt)} · {(entry.outputFormat ?? entry.format).toUpperCase()}</p>
            <details>
              <summary>Informations de traitement</summary>
              <p className="export-path">{entry.destinationPath}</p>
              {entry.substitutions !== null && <p>{entry.substitutions} substitutions</p>}
            </details>
            {entry.state === "attention" && <p>La destination peut avoir changé ou le fichier temporaire n’a pas pu être vérifié. Cette opération est bloquée.</p>}
            {(entry.state === "pending" || entry.state === "ready") && <p>Utilisez la vérification des exports interrompus pour contrôler cette opération.</p>}
            {entry.state === "published" && onReopen && !entry.canEditMappings
              && <p className="result-note">{entry.reviewSnapshotTooLarge
                ? "Cet export peut être restauré, mais sa revue dépasse la taille maximale d’enregistrement."
                : "Cet export peut être restauré, mais sa revue n’a pas été enregistrée."}</p>}
            {entry.state === "published" && <div className="result-actions">
              {entry.canEditMappings && onReopen && <button className="button" disabled={disabled}
                onClick={() => onReopen(entry.id)}>Modifier les mappings</button>}

              <button className="button" disabled={disabled} onClick={() => onAction("reveal", entry.id)}><FolderOpen size={16} aria-hidden="true" /> Ouvrir le dossier</button>
              <button className="button" disabled={disabled} onClick={() => onAction("copyFile", entry.id)}><Clipboard size={16} aria-hidden="true" /> Copier le fichier</button>
              <button className="button" disabled={disabled} onClick={() => onAction("verify", entry.id)}>Vérifier le fichier</button>
              <button className="button" disabled={disabled} onClick={() => onRestore(entry.id)}
                aria-label={`Restaurer une réponse pour ${entry.sourceName}, export du ${exportDate.format(entry.processedAt)}`}>Restaurer une réponse</button>
            </div>}
            {checks[entry.id] && <p className="feedback" role="status">{checks[entry.id]}</p>}
          </>}
        </li>
      ))}
    </ul>
  </section>;
}
