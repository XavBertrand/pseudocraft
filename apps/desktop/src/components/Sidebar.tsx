import { useState } from "react";
import { FileSpreadsheet, FileText, Presentation, Plus, Search, Settings2, Trash2, WifiOff } from "lucide-react";
import icone from "../assets/icone.svg";
import { textes, type Language } from "../lib/textes";
import type { BackendInfo, FileKind } from "../types/workspace";

export const shortDate = new Intl.DateTimeFormat("fr-FR", { day: "numeric", month: "short", year: "numeric" });
const icons = { docx: FileText, xlsx: FileSpreadsheet, pptx: Presentation, txt: FileText };

export interface SidebarEntry {
  id: string;
  name: string;
  date: string | number;
  kind: FileKind | "folder";
  caption?: string;
}

interface Props {
  entries: SidebarEntry[];
  selectedId: string;
  info?: BackendInfo;
  disabled: boolean;
  mutationsDisabled?: boolean;
  pinSelected?: boolean;
  onSelect: (id: string) => void;
  onDelete: (id: string) => void;
  onCreate?: () => void;
  canCreate?: boolean;
  onSettings?: () => void;
  settingsOpen?: boolean;
  settingsDisabled?: boolean;
  language?: Language;
  /** A permanent line under everything else. */
  note?: string;
}

export function Sidebar({ entries, selectedId, info, disabled, mutationsDisabled, pinSelected, onSelect, onDelete, onCreate, canCreate, onSettings, settingsOpen, settingsDisabled, language = "fr", note }: Props) {
  const labels = textes[language];
  const [query, setQuery] = useState("");
  const matches = entries.filter(({ name }) => name.toLocaleLowerCase("fr").includes(query.trim().toLocaleLowerCase("fr")));
  const filtered = pinSelected && !matches.some(({ id }) => id === selectedId)
    ? [...entries.filter(({ id }) => id === selectedId), ...matches] : matches;
  return (
    <aside className={onCreate ? "sidebar case-sidebar" : "sidebar"} aria-label={onCreate ? "Dossiers" : undefined}>
      <div className="brand"><img className="brand-mark" src={icone} alt="" />
        <span><strong>PseudoCraft</strong>{!onCreate && <small>ATELIER DE CONFIDENTIALITÉ</small>}</span>
      </div>
      <section className="recent" aria-labelledby="recents">
        <h2 id="recents" className={onCreate ? "sr-only" : undefined}>{onCreate ? "Mes dossiers" : "Dossiers récents"}</h2>
        {entries.length === 0 && <p className="empty-recent">{onCreate ? "Aucun dossier enregistré" : "Aucun dossier récent"}</p>}
        {onCreate && (entries.length >= 5 || query) && <label className="desk-search">
          <Search size={16} aria-hidden="true" />
          <input type="search" aria-label="Rechercher un dossier" placeholder="Rechercher…" value={query} onChange={(event) => setQuery(event.target.value)} />
        </label>}
        {query && !matches.length && <p className="empty-recent">{filtered.length ? "Aucun autre dossier ne correspond." : "Aucun dossier ne correspond."}</p>}
        <ul>
          {filtered.map((entry) => {
            const Icon = entry.kind === "folder" ? null : icons[entry.kind];
            const used = new Date(entry.date);
            return (
              <li className={selectedId === entry.id && !settingsOpen ? "selected" : ""} key={entry.id}>
                <button className="session" disabled={disabled} onClick={() => onSelect(entry.id)}
                  aria-label={entry.name} aria-current={selectedId === entry.id && !settingsOpen ? "true" : undefined}>
                  {Icon && <Icon size={21} aria-hidden="true" />}
                  <span className="session-label">
                    <span className="filename" title={entry.name}>{entry.name}</span>
                    {!onCreate && <span className="session-meta">{entry.caption && `${entry.caption} · `}<time dateTime={used.toISOString()}>{shortDate.format(used)}</time></span>}
                  </span>
                </button>
                <button className="delete-session" disabled={disabled || mutationsDisabled} onClick={() => onDelete(entry.id)} aria-label={`Supprimer ${entry.name}`}>
                  <Trash2 size={16} aria-hidden="true" />
                </button>
              </li>
            );
          })}
        </ul>
      </section>
      {onCreate && <button className="sidebar-action new-case" disabled={disabled || mutationsDisabled || !canCreate} onClick={() => { setQuery(""); onCreate(); }}><Plus size={17} aria-hidden="true" /> {labels.newCase}</button>}
      {onSettings && <button className="sidebar-action sidebar-settings" disabled={settingsDisabled} aria-current={settingsOpen ? "page" : undefined}
        onClick={onSettings}><Settings2 size={17} aria-hidden="true" /> {labels.settings}</button>}
      {note && <p className="reread-note">{note}</p>}
      {!onCreate && info?.local_only && <p className="offline"><WifiOff size={15} aria-hidden="true" /> {info.mode === "native_experimental" ? "Traitement local" : "Démonstration locale"}</p>}
    </aside>
  );
}
