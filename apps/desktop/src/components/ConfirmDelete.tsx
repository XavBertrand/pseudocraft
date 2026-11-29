import { useEffect, useRef } from "react";
import type { SessionSummary } from "../types/workspace";

export function ConfirmDelete({ session, onClose, onConfirm }: {
  session: SessionSummary;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    cancel.current?.focus();
    return () => element.close();
  }, []);

  return (
    <dialog ref={dialog} aria-labelledby="delete-title" onCancel={(event) => { event.preventDefault(); onClose(); }}>
      <h2 id="delete-title">Supprimer ce dossier ?</h2>
      <p>{session.original_filename} sera retiré de la démonstration.</p>
      <div className="flex flex-wrap justify-end gap-2">
        <button ref={cancel} type="button" className="button" onClick={onClose}>Annuler</button>
        <button type="button" className="button danger" onClick={onConfirm}>Supprimer</button>
      </div>
    </dialog>
  );
}
