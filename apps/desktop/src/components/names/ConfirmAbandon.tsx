import { useEffect, useRef } from "react";
import type { TextesRevue } from "../../lib/textesRevue";

export function ConfirmAbandon({ texts, busy, onStay, onAbandon }: {
  texts: TextesRevue;
  busy: boolean;
  onStay(): void;
  onAbandon(): void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const stay = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const element = dialog.current!;
    const opener = document.activeElement as HTMLElement | null;
    element.showModal();
    stay.current?.focus();
    // The dialog leaves the document with its component: the focus has to be given back.
    return () => { element.close(); opener?.focus(); };
  }, []);

  return <dialog ref={dialog} aria-labelledby="names-abandon-title" aria-describedby="names-abandon-text"
    onCancel={event => { event.preventDefault(); onStay(); }}>
    <h2 id="names-abandon-title">{texts.abandonTitle}</h2>
    <p id="names-abandon-text">{texts.abandonNote}</p>
    <div className="flex flex-wrap justify-end gap-2">
      <button ref={stay} type="button" className="button" onClick={onStay}>{texts.stay}</button>
      <button type="button" className="button danger" disabled={busy} onClick={onAbandon}>{texts.confirmAbandon}</button>
    </div>
  </dialog>;
}
