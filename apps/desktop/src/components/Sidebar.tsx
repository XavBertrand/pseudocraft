import { FileSpreadsheet, FileText, Presentation, Shield, Trash2, WifiOff } from "lucide-react";
import type { BackendInfo, SessionSummary } from "../types/workspace";

const date = new Intl.DateTimeFormat("fr-FR", { day: "numeric", month: "short", year: "numeric" });
const icons = { docx: FileText, xlsx: FileSpreadsheet, pptx: Presentation, txt: FileText };

interface Props {
  sessions: SessionSummary[];
  selectedId: string;
  info?: BackendInfo;
  disabled: boolean;
  onSelect: (id: string) => void;
  onDelete: (session: SessionSummary) => void;
}

export function Sidebar({ sessions, selectedId, info, disabled, onSelect, onDelete }: Props) {
  return (
    <aside className="sidebar">
      <div className="brand"><Shield aria-hidden="true" size={21} fill="#dbe5ef" /> PseudoCraft</div>
      <section className="recent" aria-labelledby="recents">
        <h2 id="recents">Dossiers récents</h2>
        {sessions.length === 0 && <p className="empty-recent">Aucun dossier récent</p>}
        <ul>
          {sessions.map((session) => {
            const Icon = icons[session.file_kind];
            return (
              <li className={selectedId === session.id ? "selected" : ""} key={session.id}>
                <button className="session" disabled={disabled} onClick={() => onSelect(session.id)}
                  aria-label={session.original_filename} aria-current={selectedId === session.id ? "true" : undefined}>
                  <Icon size={21} aria-hidden="true" />
                  <span className="session-label">
                    <span className="filename" title={session.original_filename}>{session.original_filename}</span>
                    <span className="session-meta">{session.masked_count} {info?.mode === "native_experimental" ? "substitutions" : "simulés"} · <time dateTime={session.created_at}>{date.format(new Date(session.created_at))}</time></span>
                  </span>
                </button>
                <button className="delete-session" disabled={disabled} onClick={() => onDelete(session)} aria-label={`Supprimer ${session.original_filename}`}>
                  <Trash2 size={16} aria-hidden="true" />
                </button>
              </li>
            );
          })}
        </ul>
      </section>
      {info?.local_only && <p className="offline"><WifiOff size={15} aria-hidden="true" /> {info.mode === "native_experimental" ? "TXT expérimental local" : "Démonstration locale"}</p>}
    </aside>
  );
}
