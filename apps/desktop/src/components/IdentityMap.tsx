import { useMemo, useState } from "react";
import type { ManualSpan, MappingTarget } from "../types/workspace";

type Range = Pick<ManualSpan, "start" | "end">;
type NameCategory = "person" | "organization";
export type MapRow = {
  key: string; span: Range; category: NameCategory; value: string;
  units: readonly [number, number]; page?: number;
  target?: MappingTarget; status: "automatic" | "confirmed" | "pending" | "excluded";
};
export type MapAlias = { target: MappingTarget; label: string; category: NameCategory };
export function targetKey(target: MappingTarget) {
  return target.kind === "existing" ? `group-${target.group}` : `new-${target.anchor.start}:${target.anchor.end}`;
}

export function IdentityMap({ rows, aliases, text, disabled, english, undo, redo, onUndo, onRedo,
  onLink, onExclude, onAdd, onOriginal }: {
  rows: MapRow[]; aliases: MapAlias[]; text: string; disabled: boolean; english: boolean;
  undo: boolean; redo: boolean; onUndo(): void; onRedo(): void;
  onLink(rows: MapRow[], target: MappingTarget): void;
  onExclude(row: MapRow): void;
  onAdd(value: string, category: NameCategory, start: number, end: number): void;
  onOriginal(): void;
}) {
  const tr = (fr: string, en: string) => english ? en : fr;
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [over, setOver] = useState<string>();
  const [pinned, setPinned] = useState<string>();
  const [highlight, setHighlight] = useState<string>();
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("all");
  const [query, setQuery] = useState("");
  const [adding, setAdding] = useState(false);
  const [newCategory, setNewCategory] = useState<NameCategory>("person");
  const [limit, setLimit] = useState(60);

  const lookup = useMemo(() => new Map(rows.map(row => [row.key, row])), [rows]);
  const selected = rows.filter(row => picked.has(row.key) && row.status !== "excluded");
  const active = lookup.get(pinned ?? over ?? "") ?? selected[0];
  const [from, to] = active?.units ?? [0, 0];
  const before = text.slice(Math.max(0, from - 140), from);
  const after = text.slice(to, to + 140);
  const visible = rows.filter(row =>
    (filter === "all" || row.category === filter || row.status === filter)
    && row.value.toLowerCase().includes(search.trim().toLowerCase()));
  const grouped = new Map<string, MapRow[]>();
  for (const row of visible.slice(0, limit)) {
    const key = row.target ? targetKey(row.target) : row.status;
    grouped.set(key, [...(grouped.get(key) ?? []), row]);
  }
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
  const labels = new Map(aliases.map(alias => [targetKey(alias.target), alias]));
  const targets = useMemo(() => aliases.filter(alias => selected.length === 0
    || selected.every(row => row.category === alias.category)), [aliases, selected]);
  function link(items: MapRow[], target: MappingTarget) {
    if (disabled || items.length === 0) return;
    onLink(items, target);
    setPicked(new Set());
  }

  function aliasButton(alias: MapAlias, group: MapRow[]) {
    const key = targetKey(alias.target);
    return <button type="button" className="identity-map-alias" key={key}
      disabled={disabled || (selected.length > 0 && !selected.every(row => row.category === alias.category))}
      onMouseEnter={() => setHighlight(key)} onMouseLeave={() => setHighlight(undefined)}
      onDragOver={event => { if (!disabled && event.dataTransfer.types.includes("text/x-pc-mention")) event.preventDefault(); }}
      onDrop={event => {
        if (disabled) return;
        event.preventDefault();
        const row = lookup.get(event.dataTransfer.getData("text/x-pc-mention"));
        const items = row && (picked.has(row.key) ? selected : [row]);
        if (items && items.every(item => item.category === alias.category && item.status !== "excluded")) link(items, alias.target);
      }}
      onClick={() => {
        if (selected.length > 0) link(selected, alias.target);
        else if (group.length > 0) {
          setOver(group[0].key);
          setPicked(new Set(group.filter(row => row.status !== "excluded").map(row => row.key)));
        }
      }}>{alias.label}<small>{rows.filter(row => row.target && targetKey(row.target) === key).length} {tr("mention(s)", "mention(s)")}</small></button>;
  }

  return <section className="identity-map review-card" aria-label={tr("Carte des identités", "Identity map")}>
    <header className="identity-map-tools">
      <label>{tr("Rechercher une mention", "Find a mention")}<input type="search" value={search}
        onChange={event => { setSearch(event.target.value); setLimit(60); }} /></label>
      <label>{tr("Filtrer", "Filter")}<select value={filter} onChange={event => { setFilter(event.target.value); setLimit(60); }}>
        <option value="all">{tr("Toutes les mentions", "All mentions")}</option>
        <option value="pending">{tr("À associer", "Unassigned")}</option>
        <option value="person">{tr("Personnes", "People")}</option>
        <option value="organization">{tr("Organisations", "Organizations")}</option>
        <option value="excluded">{tr("Écartées", "Excluded")}</option>
      </select></label>
      <div className="review-controls">
        <button type="button" className="button" disabled={disabled || !undo} onClick={onUndo}>{tr("Annuler l’action", "Undo action")}</button>
        <button type="button" className="button" disabled={disabled || !redo} onClick={onRedo}>{tr("Rétablir l’action", "Redo action")}</button>
        <button type="button" className="button" disabled={disabled} onClick={() => setAdding(!adding)}>{tr("Ajouter une mention", "Add a mention")}</button>
      </div>
    </header>
    {adding && <div className="identity-map-add">
      <label>{tr("Texte à retrouver", "Text to find")}<input value={query} maxLength={200} onChange={event => setQuery(event.target.value)} /></label>
      <label>{tr("Type de mention", "Mention type")}<select value={newCategory} onChange={event => setNewCategory(event.target.value as NameCategory)}>
        <option value="person">{tr("Personne", "Person")}</option><option value="organization">{tr("Organisation", "Organization")}</option>
      </select></label>
      <button type="button" className="button" onClick={onOriginal}>{tr("Sélectionner dans le texte original", "Select in the original text")}</button>
      {query.trim() && exactMatches.length === 0 && <p>{tr("Aucune occurrence libre trouvée.", "No available occurrence found.")}</p>}
      <ul className="identity-map-hits">{exactMatches.map(({start, end}) =>
        <li key={start}><button type="button" className="button" disabled={disabled} onClick={() => onAdd(text.slice(start, end), newCategory, start, end)}>
          {tr("Ajouter", "Add")} · {text.slice(Math.max(0, start - 24), start)}<mark>{text.slice(start, end)}</mark>{text.slice(end, end + 24)}
        </button></li>)}</ul>
    </div>}
    <div className="identity-map-context">
      <h3>{tr("Contexte original", "Original context")}</h3>
      {active ? <>
        <small>{active.page === undefined ? "" : `Page ${active.page} · `}{rows.filter(row => row.value === active.value).length} {tr("occurrence(s)", "occurrence(s)")}</small>
        <p>{before}<mark>{active.value}</mark>{after}</p>
        <button type="button" className="button" aria-pressed={pinned === active.key}
          onClick={() => setPinned(pinned === active.key ? undefined : active.key)}>
          {pinned === active.key ? tr("Désépingler", "Unpin") : tr("Épingler", "Pin")}
        </button>
      </> : <p>{tr("Survolez ou sélectionnez une mention.", "Hover over or select a mention.")}</p>}
    </div>
    <p>{tr("Une mention écartée reste visible dans l’export. Les décisions de confidentialité restent dans la revue.",
      "An excluded mention remains visible in the export. Privacy decisions remain in the review.")}</p>
    <div className="identity-map-labels"><strong>{tr("Mentions originales", "Original mentions")}</strong><span aria-hidden="true">→</span>
      <strong>{tr("Identités pseudonymisées", "Pseudonymized identities")}</strong></div>
    {[...grouped].map(([key, group]) => {
      const alias = labels.get(key);
      return <div key={key} className={`identity-map-group ${highlight && highlight !== key ? "identity-map-muted" : ""}`}>
        <ul>{group.map(row => <li key={row.key} className="identity-map-row">
          <button type="button" className="identity-map-mention" aria-pressed={picked.has(row.key)} draggable={!disabled && row.status !== "excluded"}
            onDragStart={event => event.dataTransfer.setData("text/x-pc-mention", row.key)}
            onMouseEnter={() => { setOver(row.key); setHighlight(key); }}
            onMouseLeave={() => setHighlight(undefined)} onFocus={() => setOver(row.key)}
            onClick={() => {
              setOver(row.key);
              const next = new Set(picked);
              if (next.has(row.key)) next.delete(row.key); else next.add(row.key);
              setPicked(next);
            }}>
            <span>{row.value}</span>
            <small>{row.page !== undefined && `P. ${row.page} · `}{row.status === "pending" ? tr("À associer", "Unassigned")
              : row.status === "excluded" ? tr("Écartée", "Excluded")
              : row.status === "automatic" ? tr("Automatique", "Automatic") : tr("Confirmée", "Confirmed")}</small>
          </button>
          {row.status === "automatic" && <button type="button" className="text-button" disabled={disabled}
            title={tr("Ce passage restera visible dans l’export.", "This passage will remain visible in the export.")}
            onClick={() => onExclude(row)}>{tr("Faux positif", "False positive")}</button>}
        </li>)}</ul>
        <div className="identity-map-connector" aria-hidden="true">{alias ? "⟶" : "·"}</div>
        {alias ? aliasButton(alias, group)
          : <p>{key === "excluded" ? tr("Non pseudonymisées", "Not pseudonymized") : tr("Non associées", "Unassigned")}</p>}
      </div>;
    })}
    {selected.length > 0 && aliases.some(alias => !grouped.has(targetKey(alias.target))) && <div className="identity-map-group">
      <span>{tr("Autres alias disponibles", "Other available aliases")}</span><span aria-hidden="true">→</span>
      <div className="review-controls">{targets.filter(alias => !grouped.has(targetKey(alias.target))).slice(0, 60).map(alias => aliasButton(alias, []))}</div>
    </div>}
    {visible.length > limit && <button type="button" className="button" onClick={() => setLimit(limit + 60)}>{tr("Voir davantage", "Show more")} ({visible.length - limit})</button>}
    {selected.length > 0 && <div className="review-controls">
      <strong>{selected.length} {tr("sélectionnée(s)", "selected")}</strong>
      <label>{tr("Rattacher à", "Link to")} <select value="" disabled={disabled} onChange={event => {
        const alias = labels.get(event.target.value); if (alias) link(selected, alias.target);
      }}>
        <option value="">{tr("Choisir un alias", "Choose an alias")}</option>
        {targets.map(alias => <option key={targetKey(alias.target)} value={targetKey(alias.target)}>{alias.label}</option>)}
      </select></label>
      <button type="button" className="button" disabled={disabled || !selected.every(row => row.category === selected[0].category)}
        onClick={() => link(selected, { kind: "new", anchor: selected[0].span })}>{tr("Créer une identité distincte", "Create separate identity")}</button>
      <button type="button" className="button" onClick={() => setPicked(new Set())}>{tr("Désélectionner", "Clear selection")}</button>
    </div>}
  </section>;
}
