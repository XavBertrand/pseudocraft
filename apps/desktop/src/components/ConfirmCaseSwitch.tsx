import { useEffect, useRef } from "react";

export function ConfirmCaseSwitch({ name, busy, error, onStay, onDiscard }: {
  name: string | null;
  busy: boolean;
  error: string | null;
  onStay: () => void;
  onDiscard: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const stay = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    stay.current?.focus();
    return () => element.close();
  }, []);

  return <dialog ref={dialog} aria-labelledby="case-switch-title" aria-describedby="case-switch-text" aria-busy={busy}
    onCancel={(event) => { event.preventDefault(); if (!busy) onStay(); }}>
    <h2 id="case-switch-title">{name ? "Changer de dossier ?" : "Fermer le dossier ?"}</h2>
    <p id="case-switch-text">{name ? `Pour ouvrir « ${name} », il faut abandonner la vérification en cours.`
      : "Pour fermer le dossier, il faut abandonner la vérification en cours."} Vos corrections et décisions en cours ne seront pas enregistrées.</p>
    {error && <p className="feedback error" role="alert">{error}</p>}
    <div className="flex flex-wrap justify-end gap-2">
      <button ref={stay} type="button" className="button" disabled={busy} onClick={onStay}>Continuer ici</button>
      <button type="button" className="button danger" disabled={busy} onClick={onDiscard}>
        {name ? "Abandonner et changer" : "Abandonner et fermer"}
      </button>
    </div>
  </dialog>;
}
