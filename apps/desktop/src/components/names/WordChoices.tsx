import { useState } from "react";
import type { TextesRevue } from "../../lib/textesRevue";
import type { Gesture, Word } from "../../review/model";

/** The corrections a word offers today: what it is, or which name it goes with. */
export function corrections(word: Word) {
  const { person, place, organization, detach, links, attach, recategorize } = word.actions;
  return person || place || organization || detach || links.length > 0 || attach.length > 0 || recategorize.length > 0;
}

export function Corrections({ word, texts, className, busy, onGesture }: {
  word: Word;
  texts: TextesRevue;
  className: string;
  busy: boolean;
  onGesture(gesture: Gesture): void;
}) {
  const [base, setBase] = useState("");
  const { actions } = word;
  return <>
    {(["person", "place", "organization"] as const).map(kind => actions[kind] && <button key={kind} type="button"
      className={className} aria-disabled={busy} onClick={() => onGesture({ kind })}>{texts.is[kind]}</button>)}
    {actions.recategorize.map(category => <button key={`as-${category}`} type="button" className={className}
      aria-disabled={busy} onClick={() => onGesture({ kind: "recategorize", category })}>{texts.sort[category]}</button>)}
    {actions.links.map(link => <button key={link.id} type="button" className={className} aria-disabled={busy}
      onClick={() => onGesture({ kind: "link", candidate: link.id })}>{texts.sameAs(link.original)}</button>)}
    {actions.detach && <button type="button" className={className} aria-disabled={busy}
      onClick={() => onGesture({ kind: "detach" })}>{texts.detach}</button>}
    {actions.attach.length > 0 && <label className="names-attach">{texts.attach}
      <select value={base} onChange={event => setBase(event.target.value)}>
        <option value="">{texts.attachNone}</option>
        {actions.attach.map(entry => <option key={entry.key} value={entry.key}>{entry.original}</option>)}
      </select></label>}
    {base !== "" && <button type="button" className={className} aria-disabled={busy}
      onClick={() => onGesture({ kind: "attach", base })}>{texts.attach}</button>}
  </>;
}
