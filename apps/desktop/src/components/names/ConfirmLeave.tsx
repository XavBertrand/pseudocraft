import { useEffect, useRef } from "react";
import type { TextesRevue } from "../../lib/textesRevue";

/** What leaving a sensitive value would show. */
export interface Leaving {
  /** Every writing which would be visible, as the document has it. */
  shown: string[];
  /** What stays replaced inside them. */
  hidden: string[];
}

/** Nothing sensitive is left visible without seeing exactly what, and how many times. */
export function ConfirmLeave({ leaving: { shown, hidden }, texts, busy, onStay, onLeave }: {
  leaving: Leaving;
  texts: TextesRevue;
  busy: boolean;
  onStay(): void;
  onLeave(): void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const stay = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const element = dialog.current!;
    const opener = document.activeElement as HTMLElement | null;
    element.showModal();
    // The protective answer is the one the keyboard gets.
    stay.current?.focus();
    return () => { element.close(); opener?.focus(); };
  }, []);

  const writings = [...new Set(shown)];
  return <dialog ref={dialog} aria-labelledby="names-leave-title" aria-describedby="names-leave-text"
    onCancel={event => { event.preventDefault(); onStay(); }}>
    <h2 id="names-leave-title">{texts.leaveTitle}</h2>
    <div id="names-leave-text">
      <p>{texts.leaveCount(shown.length)}</p>
      <ul className="names-leaving">{writings.map(writing => <li key={writing}>
        <strong>{writing}</strong> {texts.times(shown.filter(other => other === writing).length)}</li>)}</ul>
      {hidden.length > 0 && <p>{texts.leaveKeeps([...new Set(hidden)].join(", "))}</p>}
    </div>
    <div className="flex flex-wrap justify-end gap-2">
      <button ref={stay} type="button" className="button" onClick={onStay}>{texts.leaveStay}</button>
      <button type="button" className="button danger" disabled={busy} onClick={onLeave}>{texts.leaveConfirm}</button>
    </div>
  </dialog>;
}
