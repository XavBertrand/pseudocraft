import { useEffect, useRef } from "react";
import type { Language } from "../../lib/textes";
import { textesMessage } from "../../lib/textesMessage";

/** Asked only when a message was written and not copied. */
export function ConfirmLeaveMessage({ language, onStay, onLeave }: { language: Language; onStay(): void; onLeave(): void }) {
  const texts = textesMessage[language];
  const dialog = useRef<HTMLDialogElement>(null);
  const stay = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const element = dialog.current!;
    element.showModal?.();
    stay.current?.focus();
    return () => element.close?.();
  }, []);
  return <dialog ref={dialog} aria-labelledby="message-leave-title"
    onCancel={event => { event.preventDefault(); onStay(); }}>
    <h2 id="message-leave-title">{texts.leaveTitle}</h2>
    <p>{texts.leaveNote}</p>
    <div className="flex flex-wrap justify-end gap-2">
      <button ref={stay} type="button" className="button" onClick={onStay}>{texts.stay}</button>
      <button type="button" className="button danger" onClick={onLeave}>{texts.leave}</button>
    </div>
  </dialog>;
}
