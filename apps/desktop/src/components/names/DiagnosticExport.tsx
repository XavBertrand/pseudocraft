import { useRef, useState } from "react";
import type { TextesRevue } from "../../lib/textesRevue";

/** The diagnostic exports the review offers when the native side allows them. */
export function DiagnosticExport({ texts, disabled, onSave }: {
  texts: TextesRevue;
  disabled: boolean;
  onSave(advanced?: boolean): Promise<boolean>;
}) {
  const [state, setState] = useState<"saving" | "saved" | "failed">();
  const dialog = useRef<HTMLDialogElement>(null);
  const saving = useRef(false);
  const words = texts.diagnostic;
  async function save(advanced: boolean) {
    if (disabled || saving.current) return;
    saving.current = true;
    setState("saving");
    try {
      setState(await onSave(advanced) ? "saved" : undefined);
    } catch {
      setState("failed");
    } finally {
      saving.current = false;
    }
  }
  const off = disabled || state === "saving";
  return <details className="names-diagnostic">
    <summary>{words.title}</summary>
    <button type="button" className="button" disabled={off} onClick={() => void save(false)}>{words.json}</button>
    <button type="button" className="button" disabled={off} onClick={() => dialog.current?.showModal()}>{words.trace}</button>
    {state === "saved" && <p role="status">{words.saved}</p>}
    {state === "failed" && <p role="alert">{words.failed}</p>}
    <dialog ref={dialog} aria-label={words.trace}>
      <p>{words.warning}</p>
      <div className="names-card-actions">
        <button type="button" className="button" onClick={() => dialog.current?.close()}>{words.cancel}</button>
        <button type="button" className="button primary" disabled={off}
          onClick={() => { dialog.current?.close(); void save(true); }}>{words.confirm}</button>
      </div>
    </dialog>
  </details>;
}
