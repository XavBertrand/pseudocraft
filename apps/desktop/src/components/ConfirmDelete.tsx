import { useEffect, useRef } from "react";

export function ConfirmDelete({ name, durable = false, busy, error, onClose, onConfirm }: {
  name: string;
  durable?: boolean;
  busy: boolean;
  error: string | null;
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
    <dialog ref={dialog} aria-labelledby="delete-title" aria-busy={busy} onCancel={(event) => { event.preventDefault(); if (!busy) onClose(); }}>
      <h2 id="delete-title">Supprimer ce dossier ?</h2>
      <p>{durable ? `La suppression de « ${name} » retire définitivement son historique et ses dictionnaires. Les fichiers exportés seront conservés, mais PseudoCraft ne pourra plus restaurer leurs pseudonymes.` : `${name} sera retiré de la démonstration.`}</p>
      {error && <p className="feedback error" role="alert">{error}</p>}
      <div className="flex flex-wrap justify-end gap-2">
        <button ref={cancel} type="button" className="button" disabled={busy} onClick={onClose}>Annuler</button>
        <button type="button" className="button danger" disabled={busy} onClick={onConfirm}>Supprimer</button>
      </div>
    </dialog>
  );
}
