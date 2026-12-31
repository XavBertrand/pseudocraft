import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { TextesRevue } from "../../lib/textesRevue";
import type { Gesture, Word, WordCategory } from "../../review/model";
import { excerpt } from "../../review/view";
import { Categories, HideAs, NameChoices, WordNotes } from "./WordMenu";

export type Tab = "questions" | "hidden" | "visible";
/** A word to bring into view in the panel. `seq` asks again for the same one. */
export interface Target { id: string; seq: number; focus: boolean }

const categories: WordCategory[] = ["personne", "lieu", "organisme", "date", "numero", "autre"];
const plain = (value: string) => value.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

function Eye({ crossed }: { crossed: boolean }) {
  return <svg className="names-eye" viewBox="0 0 24 24" aria-hidden="true">
    <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12Z" />
    <circle cx="12" cy="12" r="2.8" />{crossed && <path d="M4.5 19.5 19.5 4.5" />}
  </svg>;
}

export function SidePanel({ text, words, asked, chosen, tab, target, replacements, texts, busy, working, locked, onTab, onShow,
  canLeave, onOpen, onGesture, onHideAll, children }: {
  text: string;
  words: Word[];
  /** Words which have been a question in this review: they keep their card. */
  asked: ReadonlySet<string>;
  /** Words whose state the user changed. */
  chosen: ReadonlySet<string>;
  tab: Tab;
  target: Target | null;
  replacements: ReadonlyMap<string, string>;
  texts: TextesRevue;
  busy: boolean;
  /** Words whose choice is being applied. */
  working: ReadonlySet<string>;
  locked: boolean;
  canLeave: boolean;
  onTab(tab: Tab): void;
  /** Shows the next occurrence of a word in the document. */
  onShow(word: Word): void;
  /** Shows a word and what can be done with it. */
  onOpen(word: Word): void;
  onGesture(word: Word, gesture: Gesture): void;
  onHideAll(): void;
  children?: ReactNode;
}) {
  const [search, setSearch] = useState("");
  const [correcting, setCorrecting] = useState<string | null>(null);
  const panel = useRef<HTMLDivElement>(null);
  const questions = words.filter(word => word.state === "question");
  const hidden = words.filter(word => word.state === "hidden");
  const visible = words.filter(word => word.state === "visible" || word.state === "oubli");
  const cards = words.filter(word => word.state === "question" || asked.has(word.id));
  const edit = (word: Word) => !locked && <button type="button" className="text-button" data-opens=""
    aria-label={`${texts.change} : ${word.text}`} onClick={() => onOpen(word)}>{texts.change}</button>;

  useEffect(() => {
    if (!target) return;
    const item = [...panel.current!.querySelectorAll<HTMLElement>("[data-word]")]
      .find(element => element.dataset.word === target.id);
    if (!item) return;
    const fold = item.closest("details");
    if (fold) fold.open = true;
    item.scrollIntoView?.({ block: "nearest" });
    item.querySelector<HTMLElement>("button:not([aria-disabled=true], .names-quote)")?.[target.focus ? "focus" : "blur"]();
  }, [target?.seq, tab]);

  const applying = (word: Word) => working.has(word.id) ? { "aria-busy": true, "data-working": "" } : {};
  const name = (word: Word) => <>
    {word.text}{word.state === "hidden" && replacements.has(word.id) && <> → <strong>{replacements.get(word.id)}</strong></>}
    <small>{word.occurrences.length > 1 && ` ${texts.times(word.occurrences.length)}`}
      {word.attachedTo !== undefined && ` ${texts.attachedTo(word.attachedTo)}`}
      {word.near !== undefined && ` ${texts.alike(word.near)}`}</small>
  </>;
  const row = (word: Word) =>
    <li key={word.id} data-word={word.id} {...applying(word)} className={`names-row of-${word.category ?? "autre"}${target?.id === word.id ? " here" : ""}`}>
      <button type="button" className="names-show" data-opens="" onClick={() => onShow(word)}>{name(word)}</button>
      {edit(word)}
    </li>;
  const chip = (word: Word) => <li key={word.id} data-word={word.id}>
    <button type="button" className={`names-chip${target?.id === word.id ? " here" : ""}`} data-opens=""
      onClick={() => onOpen(word)}>{word.text}</button></li>;

  function card(word: Word) {
    const here = target?.id === word.id ? " here" : "";
    if (word.state !== "question") {
      const hiddenNow = word.state === "hidden";
      return <li key={word.id} data-word={word.id} {...applying(word)} className={`names-card answered ${hiddenNow ? "is-hidden" : "is-visible"}${here}`}>
        <Eye crossed={hiddenNow} />
        <button type="button" className="names-show" data-opens="" onClick={() => onShow(word)}>
          <strong>{word.text}</strong> {hiddenNow ? texts.answeredHidden(texts.kinds[word.category ?? "autre"]) : texts.answeredVisible}
        </button>
        {edit(word)}
      </li>;
    }
    const at = word.occurrences.find(item => item.state === "question") ?? word.occurrences[0];
    const quote = at && excerpt(text, at.from, at.to);
    const question = word.plural ? texts.alsoHide(word.text) : texts.question(word.text, word.category ?? "autre");
    const left: Gesture | null = word.actions.keep ? { kind: "keep" }
      : word.actions.leave && canLeave ? { kind: "leave" } : null;
    const folded = correcting === word.id;
    return <li key={word.id} data-word={word.id} {...applying(word)} className={`names-card${here}`} aria-label={question}>
      <strong>{question}</strong>
      {quote && <button type="button" className="names-quote" data-opens="" title={texts.showPassage}
        onClick={() => onShow(word)}>{quote.before}<mark>{quote.value}</mark>{quote.after}</button>}
      {!locked && word.choose && <HideAs texts={texts} busy={busy} more={folded} onMore={() => setCorrecting(word.id)}
        onHide={category => onGesture(word, category ? { kind: "category", category } : { kind: "hide" })} />}
      <div className="names-card-actions">
        {!locked && word.actions.hide && !word.choose && <button type="button" className="button primary" aria-disabled={busy}
          onClick={() => onGesture(word, { kind: "hide" })}>{texts.hide}</button>}
        {!locked && left && <button type="button" className="button" aria-disabled={busy}
          onClick={() => onGesture(word, left)}>{texts.keep}</button>}
        {!locked && !word.choose && <button type="button" className="text-button" aria-expanded={folded}
          onClick={() => setCorrecting(folded ? null : word.id)}>{texts.changeCategory}</button>}
      </div>
      <WordNotes word={word} texts={texts} />
      {folded && !locked && <>
        {!word.choose && <Categories word={word} texts={texts} busy={busy} onGesture={gesture => onGesture(word, gesture)} />}
        <NameChoices word={word} texts={texts} busy={busy} onGesture={gesture => onGesture(word, gesture)} />
      </>}
    </li>;
  }

  function hiddenPanel() {
    const wanted = plain(search);
    const found = hidden.filter(word => plain(`${word.text} ${replacements.get(word.id) ?? ""}`).includes(wanted));
    const mine = found.filter(word => chosen.has(word.id));
    return <>
      <input type="search" className="names-search" placeholder={texts.search} aria-label={texts.search} value={search}
        onChange={event => setSearch(event.target.value)} />
      {mine.length > 0 && <section className="names-mine"><h2>{texts.choices}</h2>
        <ul>{mine.map(row)}</ul></section>}
      {categories.map(category => {
        const list = found.filter(word => !chosen.has(word.id) && (word.category ?? "autre") === category);
        return list.length > 0 && <section key={category} className="names-group">
          <h2 className={`names-key of-${category}`}>{texts.legend[category]}</h2>
          <ul>{list.map(row)}</ul></section>;
      })}
      {found.length === 0 && <p>{hidden.length ? texts.noMatch : texts.nothingHidden}</p>}
    </>;
  }

  function visiblePanel() {
    // Sensitive values the user left visible are always flagged, first.
    const flagged = words.filter(word => word.confirmed);
    const rest = visible.filter(word => !word.confirmed);
    const mine = rest.filter(word => word.state === "visible" && chosen.has(word.id));
    const missed = rest.filter(word => word.state === "oubli" && !word.folded);
    const folded = rest.filter(word => word.state === "oubli" && word.folded);
    const ordinary = rest.filter(word => word.state === "visible" && !chosen.has(word.id));
    return <>
      {flagged.length > 0 && <section className="names-flagged"><h2>{texts.leftTitle}</h2>
        <ul>{flagged.map(word => <li key={word.id} data-word={word.id} {...applying(word)}
          className={`names-row${target?.id === word.id ? " here" : ""}`}>
          <button type="button" className="names-show" data-opens="" onClick={() => onShow(word)}>{name(word)}</button>
          {!locked && word.actions.hide && <button type="button" className="text-button" aria-disabled={busy}
            aria-label={`${texts.hideAgain} : ${word.text}`} onClick={() => onGesture(word, { kind: "hide" })}>{texts.hideAgain}</button>}
          {edit(word)}
        </li>)}</ul></section>}
      {mine.length > 0 && <section className="names-mine"><h2>{texts.choices}</h2>
        <ul>{mine.map(row)}</ul></section>}
      {missed.length + folded.length > 0 && <section className="names-group">
        <h2>{texts.missTitle}</h2><p>{texts.missNote}</p>
        <ul className="names-chips">{missed.map(chip)}</ul>
        {folded.length > 0 && <details><summary>{texts.otherWords(folded.length)}</summary>
          <ul className="names-chips">{folded.map(chip)}</ul></details>}
      </section>}
      {ordinary.length > 0 && <details><summary>{texts.ordinary(ordinary.length)}</summary>
        <ul>{ordinary.map(row)}</ul></details>}
      {visible.length === 0 && <p>{texts.nothingVisible}</p>}
    </>;
  }

  const tabs: [Tab, ReactNode][] = [
    ["questions", questions.length ? <span className="names-count ask">{questions.length}</span> : <span aria-hidden="true">✓</span>],
    ["hidden", <span className="names-count">{hidden.length}</span>],
    ["visible", <span className="names-count">{visible.length}</span>],
  ];
  function arrows(event: KeyboardEvent<HTMLDivElement>) {
    const by = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (!by) return;
    event.preventDefault();
    const next = (tabs.findIndex(([id]) => id === tab) + by + tabs.length) % tabs.length;
    onTab(tabs[next]![0]);
    (event.currentTarget.children[next] as HTMLElement).focus();
  }

  return <aside className="names-side" aria-label={texts.control}>
    <div className="names-tabs" role="tablist" onKeyDown={arrows}>
      {tabs.map(([id, count]) => <button key={id} type="button" role="tab" id={`names-tab-${id}`} aria-controls="names-panel"
        aria-selected={tab === id} tabIndex={tab === id ? 0 : -1} onClick={() => onTab(id)}>{texts.tabs[id]} {count}</button>)}
    </div>
    <div ref={panel} className="names-panel" role="tabpanel" id="names-panel" aria-labelledby={`names-tab-${tab}`}>
      {tab === "questions" ? <>
        <div className="names-all">
          <span>{questions.length ? texts.openQuestions(questions.length) : texts.allAnswered}</span>
          {!locked && questions.length > 1 && <button type="button" className="text-button" aria-disabled={busy}
            onClick={onHideAll}>{texts.hideAll(questions.length)}</button>}
        </div>
        <ul className="names-cards">{cards.map(card)}</ul>
      </> : tab === "hidden" ? hiddenPanel() : visiblePanel()}
      {children}
    </div>
  </aside>;
}
