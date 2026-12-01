import { Clipboard, FolderOpen } from "lucide-react";
import { messageFor } from "../lib/backend";
import type { DocumentRecord } from "../types/workspace";
import { shortDate } from "./Sidebar";

const status = {
  pending: "Export interrompu",
  ready: "Export interrompu",
  attention: "Intervention nécessaire",
  aborted: "Export abandonné",
  published: "Exporté",
};

export function revisionLabel(id: string) {
  return `Révision ${id.slice(0, 8)}`;
}

export function CaseHistory({ documents, disabled, checks, onAction, onRestore }: {
  documents: DocumentRecord[];
  disabled: boolean;
  checks: Record<string, string>;
  onAction: (action: "verify" | "reveal" | "copyFile", id: string) => void;
  onRestore: (id: string) => void;
}) {
  return <section className="document-panel" aria-labelledby="history">
    <h2 id="history">Historique des documents</h2>
    {!documents.length && <p>Aucun document traité.</p>}
    <ul className="case-history">
      {documents.map((entry) => (
        <li key={entry.id} className="result-card">
          {entry.error !== null ? <>
            <strong>Intervention nécessaire</strong>
            <p>{messageFor(entry.error, "Impossible de lire cette opération.", true)}</p>
            <small>Opération {entry.id}</small>
          </> : <>
            <div className="history-title">
              <strong>{entry.sourceName}</strong>
              <span>{status[entry.state]}</span>
            </div>
            <p className="result-note">{shortDate.format(entry.processedAt)} · {entry.format.toUpperCase()} · {revisionLabel(entry.revisionId)}</p>
            <details>
              <summary>Informations de traitement</summary>
              <p className="export-path">{entry.destinationPath}</p>
              {entry.substitutions !== null && <p>{entry.substitutions} substitutions</p>}
              {entry.state !== "published" && <small>Opération {entry.id}</small>}
            </details>
            {entry.state === "attention" && <p>La destination peut avoir changé ou le fichier temporaire n’a pas pu être vérifié. Cette opération est bloquée.</p>}
            {(entry.state === "pending" || entry.state === "ready") && <p>Utilisez la vérification des exports interrompus pour contrôler cette opération.</p>}
            {entry.state === "published" && <div className="result-actions">
              <button className="button" disabled={disabled} onClick={() => onAction("reveal", entry.id)}><FolderOpen size={16} aria-hidden="true" /> Ouvrir le dossier</button>
              <button className="button" disabled={disabled} onClick={() => onAction("copyFile", entry.id)}><Clipboard size={16} aria-hidden="true" /> Copier le fichier</button>
              <button className="button" disabled={disabled} onClick={() => onAction("verify", entry.id)}>Vérifier le fichier</button>
              <button className="button" disabled={disabled} onClick={() => onRestore(entry.id)}>Restaurer avec cette révision</button>
            </div>}
            {checks[entry.id] && <p className="feedback" role="status">{checks[entry.id]}</p>}
          </>}
        </li>
      ))}
    </ul>
  </section>;
}
