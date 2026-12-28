import { useEffect, useState } from "react";
import { messageFor } from "../lib/backend";
import { textes, type Language } from "../lib/textes";
import type { ModelInstallation as Sizes, ModelStatus } from "../types/workspace";

/** The one click which installs what the names version needs. Nothing is
 * fetched until the button is pressed. */
export function ModelInstallation({ model, sizes, running, failure, disabled, language, onInstall, onCancel, onImport }: {
  model: ModelStatus;
  sizes: () => Promise<Sizes>;
  running: boolean;
  /** Why the last attempt stopped. */
  failure: unknown;
  disabled: boolean;
  language: Language;
  onInstall: () => void;
  onCancel: () => void;
  onImport: () => void;
}) {
  const labels = textes[language].models;
  const [info, setInfo] = useState<Sizes | null>(null);
  const [cancelling, setCancelling] = useState(false);
  useEffect(() => {
    if (running) return;
    setCancelling(false);
    let watching = true;
    void sizes().then((next) => { if (watching) setInfo(next); }).catch(() => undefined);
    return () => { watching = false; };
  }, [running, sizes]);

  const written = (bytes: number) => {
    const [unit, value, digits] = bytes >= 1e9 ? [labels.units.giga, bytes / 1e9, 2] as const : [labels.units.mega, bytes / 1e6, 0] as const;
    return `${value.toLocaleString(language, { minimumFractionDigits: digits, maximumFractionDigits: digits })}\u00a0${unit}`;
  };
  const ready = [model.nemo, model.ocr, model.orientation, model.slanet].every((pack) => pack?.state === "ready");
  const done = model.installation;
  const missing = info ? info.total - info.received : 0;
  const full = info !== null && info.free !== null && info.free < missing;
  // A folder being checked and copied reports no bytes and cannot be stopped.
  const copying = done !== undefined && done.step === undefined;

  return <section className="model-installation" aria-label={labels.title}>
    <h2>{labels.title}</h2>
    {copying ? <>
      <p role="status">{labels.copying}</p>
      <progress aria-label={labels.copying} />
    </> : running ? <>
      <p role="status">{labels.running}{done?.step ? ` · ${labels.steps[done.step]}` : ""}</p>
      <progress aria-label={labels.running} max={done?.total} value={done?.received} />
      {done && <p>{written(done.received)} / {written(done.total)}</p>}
      <button type="button" className="button" disabled={cancelling}
        onClick={() => { setCancelling(true); onCancel(); }}>{cancelling ? labels.cancelling : labels.cancel}</button>
    </> : ready ? <p role="status">{labels.ready}</p> : info && <>
      <p>{info.interrupted ? labels.interrupted(written(info.received)) : labels.offer(written(info.total))}</p>
      {info.free !== null && <p>{labels.free(written(info.free))}</p>}
      {full && <p className="feedback error" role="alert">{labels.noSpace(written(missing))}</p>}
      {failure !== null && <p className="feedback error" role="alert">
        {failure === "model_download" ? labels.network : messageFor(failure, labels.network, true, language)}</p>}
      <div className="result-actions">
        <button type="button" className="button primary" disabled={disabled || full} onClick={onInstall}>
          {info.interrupted ? labels.resume : labels.install(written(info.total))}</button>
        <button type="button" className="button" disabled={disabled} onClick={onImport}>{labels.folder}</button>
      </div>
    </>}
  </section>;
}
