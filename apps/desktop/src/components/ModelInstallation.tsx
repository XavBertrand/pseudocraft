import { Fragment, useEffect, useState } from "react";
import { messageFor } from "../lib/backend";
import { textes, type Language } from "../lib/textes";
import type { InstallStep, ModelInstallation as Installed, ModelStatus } from "../types/workspace";

/** Everything the names version needs, in one table and one button. Nothing is
 * fetched until the button is pressed. */
export function ModelInstallation({ model, sizes, running, failure, disabled, language, onInstall, onCancel, onImport }: {
  model: ModelStatus;
  sizes: () => Promise<Installed>;
  running: boolean;
  /** Why the last attempt stopped. */
  failure: unknown;
  disabled: boolean;
  language: Language;
  /** `alongside`: documents can be read already, so they go on meanwhile. */
  onInstall: (alongside: boolean) => void;
  onCancel: () => void;
  onImport: () => void;
}) {
  const labels = textes[language].models;
  const [info, setInfo] = useState<Installed | null>(null);
  const [cancelling, setCancelling] = useState(false);
  // What the verification of each step found. A later step, such as
  // transcription, adds its line here and in the texts.
  const packs: Record<InstallStep, ModelStatus["nemo"]> = {
    detection: model.nemo, reading: model.ocr, orientation: model.orientation, tables: model.slanet,
    transcription: model.transcription,
  };
  const verified = Object.values(packs).map((pack) => pack?.state).join();
  useEffect(() => {
    if (running) return;
    setCancelling(false);
    let watching = true;
    void sizes().then((next) => { if (watching) setInfo(next); }).catch(() => undefined);
    return () => { watching = false; };
  }, [running, sizes, verified]);

  const written = (bytes: number) => {
    // Licences alone weigh a few kilobytes: never "0".
    if (bytes < 1e6) return labels.units.under;
    const [unit, value, digits] = bytes >= 1e9 ? [labels.units.giga, bytes / 1e9, 2] as const : [labels.units.mega, bytes / 1e6, 0] as const;
    return `${value.toLocaleString(language, { minimumFractionDigits: digits, maximumFractionDigits: digits })}\u00a0${unit}`;
  };
  const done = model.installation;
  // A folder being checked and copied reports no bytes and cannot be stopped.
  const copying = done !== undefined && done.step === undefined;
  const busy = running || copying;
  const reached = info?.steps.findIndex((step) => step.step === done?.step) ?? -1;
  const rows = (info?.steps ?? []).map((step, index) => {
    const pack = packs[step.step];
    // What a pack wrong in place still lacks cannot be counted: all of it.
    const missing = step.bytes - step.received || step.bytes;
    const damaged = pack?.state === "failed" && ["model_invalid", "ocr_model_invalid"].includes(pack.error);
    const state = running && index === reached ? "working"
      : running && index < reached || pack?.state === "ready" ? "ready"
      : pack?.state === "loading" || pack?.state === "downloading" ? "working"
      : damaged ? "damaged"
      : step.interrupted ? "interrupted"
      : "absent";
    // Read again and nothing fetched: "in progress" would pass for a download.
    const verifying = state === "working" && !running && pack?.state === "loading";
    return { step: step.step, state: verifying ? "verifying" : state, missing };
  });
  const wanting = rows.filter((row) => row.state !== "ready");
  const ready = rows.length > 0 && wanting.length === 0;
  const checking = wanting.some((row) => row.state === "working" || row.state === "verifying");
  const missing = wanting.reduce((sum, row) => sum + row.missing, 0);
  const full = info !== null && info.free !== null && info.free < missing;
  const action = wanting.some((row) => row.state === "interrupted") ? labels.resume
    : wanting.length === rows.length && !wanting.some((row) => row.state === "damaged") ? labels.installAll(written(info?.total ?? 0))
    : labels.installMissing(written(missing));
  const stateLabel = (row: (typeof rows)[number]) => row.state === "absent" ? labels.states.absent(written(row.missing))
    : labels.states[row.state as "ready" | "working" | "verifying" | "damaged" | "interrupted"];

  return <section className="model-installation" aria-label={labels.title}>
    <h2>{labels.title}</h2>
    {info && <table className="model-table">
      <thead><tr><th scope="col">{labels.feature}</th><th scope="col">{labels.state}</th></tr></thead>
      <tbody>
        {rows.map((row) => <tr key={row.step}><th scope="row">{(labels.steps as Record<InstallStep, string>)[row.step]}</th><td>{stateLabel(row)}</td></tr>)}
      </tbody>
    </table>}
    {copying ? <>
      <p role="status">{labels.copying}</p>
      <progress aria-label={labels.copying} />
    </> : running ? <>
      <p role="status">{labels.running}</p>
      <progress aria-label={labels.running} max={done?.total} value={done?.received} />
      {done && <p>{written(done.received)} / {written(done.total)}</p>}
      {info && info.free !== null && <p>{labels.free(written(info.free))}</p>}
      <button type="button" className="button" disabled={cancelling}
        onClick={() => { setCancelling(true); onCancel(); }}>{cancelling ? labels.cancelling : labels.cancel}</button>
    </> : ready ? <p role="status">{labels.ready}</p> : info && !checking && <>
      {info.free !== null && <p>{labels.free(written(info.free))}</p>}
      {full && <p className="feedback error" role="alert">{labels.noSpace(written(missing))}</p>}
      {failure !== null && <p className="feedback error" role="alert">
        {failure === "model_download" ? labels.network : messageFor(failure, labels.network, true, language)}</p>}
      <div className="result-actions">
        <button type="button" className="button primary" disabled={disabled || busy || full} onClick={() => onInstall(wanting.every((row) => row.step === "transcription"))}>{action}</button>
        <button type="button" className="text-button" disabled={disabled || busy} onClick={onImport}>{labels.folder}</button>
      </div>
    </>}
    {info && <details className="technical">
      <summary>{textes[language].technical}</summary>
      <dl>
        {[[labels.model, info.repository], [labels.revision, info.revision], [labels.processor, labels.cpu]]
          .map(([name, value]) => value && <Fragment key={name}><dt>{name}</dt><dd>{value}</dd></Fragment>)}
      </dl>
      {info.old > 0 && <p>{labels.old(written(info.old))}</p>}
    </details>}
  </section>;
}
