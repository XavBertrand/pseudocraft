import { useEffect, useId, useRef, type ReactNode } from "react";

/** A modal dialog; Escape asks to close it. */
export function Dialog({ title, className, cross, onClose, children }: {
  title: string;
  className?: string;
  /** A cross which leaves. */
  cross?: { label: string; leave: () => void };
  onClose: () => void;
  children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useId();
  useEffect(() => {
    const element = dialog.current!;
    element.showModal?.();
    return () => element.close?.();
  }, []);
  return <dialog ref={dialog} className={className} aria-labelledby={heading}
    onCancel={(event) => {
      event.preventDefault();
      // A question asked over another dialog is answered alone.
      event.stopPropagation();
      onClose();
    }}>
    {cross && <button type="button" className="audio-cross" aria-label={cross.label} onClick={cross.leave}>×</button>}
    <h2 id={heading}>{title}</h2>
    {children}
  </dialog>;
}
