import { useEffect, useId, useRef, type ReactNode } from "react";

/** A modal dialog; Escape asks to close it. */
export function Dialog({ title, className, onClose, children }: {
  title: string;
  className?: string;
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
    onCancel={(event) => { event.preventDefault(); onClose(); }}>
    <h2 id={heading}>{title}</h2>
    {children}
  </dialog>;
}
