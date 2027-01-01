import { useEffect, useRef, useState } from "react";
import type { TextesRevue } from "../../lib/textesRevue";
import { isNeutralLabel, wordKinds } from "../../review/categories";
import type { WordKind } from "../../types/workspace";
import type { Gesture, Word } from "../../review/model";

interface Props {
  word: Word;
  texts: TextesRevue;
  busy: boolean;
  onGesture(gesture: Gesture): void;
}

/** The ten categories, the current one pressed. None is ever imposed. */
export function Categories({ word, texts, busy, onGesture }: Props) {
  return <div className="names-sorts" role="group" aria-label={texts.category}>
    {wordKinds.map(category => <button key={category} type="button" className="button" aria-pressed={word.kind === category}
      aria-disabled={busy} onClick={() => { if (!busy && word.kind !== category) onGesture({ kind: "category", category }); }}>
      {texts.sort[category]}</button>)}
  </div>;
}

const firstKinds: readonly WordKind[] = ["person", "place", "organization", "other"];

/**
 * Hides what nothing gives a category to, in one click. It is then the only list
 * of categories on screen: the others are added to it. "Other" says nothing of
 * the word, which takes the neutral label.
 */
export function HideAs({ texts, busy, more, onMore, onHide }: {
  texts: TextesRevue;
  busy: boolean;
  more: boolean;
  onMore(): void;
  onHide(category?: WordKind): void;
}) {
  const list = useRef<HTMLDivElement>(null);
  const asked = useRef(false);
  useEffect(() => {
    // The button which had the focus is gone: go on to what it added.
    if (more && asked.current) list.current?.querySelector<HTMLElement>('[data-kind="address"]')?.focus();
  }, [more]);
  const offered = more ? wordKinds : firstKinds;
  return <div ref={list} className="names-sorts names-hide-as" role="group" aria-label={texts.hideAs}>
    <span>{texts.hideAs} :</span>
    {offered.map(category => <button key={category} type="button" className="button" data-kind={category}
      aria-disabled={busy} onClick={() => { if (!busy) onHide(category === "other" ? undefined : category); }}>
      {texts.sort[category]}</button>)}
    {!more && <button type="button" className="text-button"
      onClick={() => { asked.current = true; onMore(); }}>{texts.moreChoices}</button>}
  </div>;
}

/** What only names offer: attaching, detaching, linking to a saved identity. */
export function NameChoices({ word, texts, busy, onGesture }: Props) {
  const [base, setBase] = useState("");
  const { links, detach, attach } = word.actions;
  if (!links.length && !detach && !attach.length) return null;
  return <div className="names-sorts">
    {links.map(link => <button key={link.id} type="button" className="button" aria-disabled={busy}
      onClick={() => onGesture({ kind: "link", candidate: link.id })}>{texts.sameAs(link.original)}</button>)}
    {detach && <button type="button" className="button" aria-disabled={busy}
      onClick={() => onGesture({ kind: "detach" })}>{texts.detach}</button>}
    {attach.length > 0 && <label className="names-attach">{texts.attach}
      <select value={base} onChange={event => setBase(event.target.value)}>
        <option value="">{texts.attachNone}</option>
        {attach.map(entry => <option key={entry.key} value={entry.key}>{entry.original}</option>)}
      </select></label>}
    {base !== "" && <button type="button" className="button" aria-disabled={busy}
      onClick={() => onGesture({ kind: "attach", base })}>{texts.attach}</button>}
  </div>;
}

/** What the user has to know about a word before choosing. */
export function WordNotes({ word, texts, replacement }: { word: Word; texts: TextesRevue; replacement?: string }) {
  return <>
    {word.attachedTo !== undefined && <p className="names-note">{texts.attachedTo(word.attachedTo)}</p>}
    {word.near !== undefined && <p className="names-note">{texts.alike(word.near)}</p>}
    {word.compound.length > 0 && <p className="names-note">{texts.compound(word.compound.join(", "))}</p>}
    {word.confirmed && <p className="names-note names-flag">{texts.leftFlag}</p>}
    {replacement !== undefined && isNeutralLabel(replacement) && <p className="names-note">
      {word.chosen && word.chosen !== "other" ? texts.neutral : texts.neutralOther}</p>}
  </>;
}

/** The same menu wherever a word is opened: hide, leave visible, category, undo. */
export function WordMenu({ canLeave, more, onMore, ...props }: Props & {
  /** Whether the whole list is shown, where the word has no category yet. */
  more: boolean;
  onMore(): void;
  /** Whether a sensitive value can be shown before it is left. */
  canLeave: boolean;
}) {
  const { word, texts, busy, onGesture } = props;
  const { hide, keep, leave, reopen } = word.actions;
  const many = word.occurrences.length > 1;
  const hidden = word.state === "hidden";
  const visible = word.state === "visible" || word.state === "oubli";
  const left: Gesture | null = keep ? { kind: "keep" } : leave && canLeave ? { kind: "leave" } : null;
  const state = (pressed: boolean, label: string, gesture: Gesture | null) => (pressed || gesture !== null)
    && <button type="button" className="button" aria-pressed={pressed} aria-disabled={busy}
      onClick={() => { if (!busy && !pressed) onGesture(gesture!); }}>{label}</button>;

  return <>
    {word.choose && <HideAs texts={texts} busy={busy} more={more} onMore={onMore}
      onHide={category => onGesture(category ? { kind: "category", category } : { kind: "hide" })} />}
    <div className="names-sorts">
      {!word.choose && state(hidden, many ? texts.hideEverywhere : texts.hide, hide ? { kind: "hide" } : null)}
      {state(visible, many ? texts.keepEverywhere : texts.keepVisible, visible ? null : left)}
    </div>
    {!word.choose && <>
      <p className="names-note">{texts.category}</p>
      <Categories {...props} />
    </>}
    <NameChoices {...props} />
    {reopen && <button type="button" className="text-button" aria-disabled={busy}
      onClick={() => onGesture({ kind: "reopen" })}>{texts.reopen}</button>}
  </>;
}
