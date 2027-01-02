import type { Update } from "../hooks/useUpdate";
import { textes, type Language } from "../lib/textes";

/** What the state says and offers, the same in the banner and in the settings.
 * Only the sentence is a live region: the percentage is outside it. */
function UpdateState({ update, language, later }: {
  update: Update;
  language: Language;
  /** The banner can be put off. */
  later?: boolean;
}) {
  const labels = textes[language].update;
  const { status, cancelling } = update;
  const failed = status.state === "failed" ? status.reason : null;
  const sentence = status.state === "available" ? labels.available(status.version)
    : status.state === "downloading" ? labels.downloading(status.version)
    : status.state === "preparing" ? labels.preparing
    : status.state === "ready" ? labels.ready(status.version)
    : failed ? labels.failures[failed]
    // Only the settings say these.
    : later ? ""
    : status.state === "checking" ? labels.checking
    : status.state === "up_to_date" ? labels.upToDate
    : status.state === "check_failed" ? labels.checkFailed : "";
  const percent = status.state === "downloading" && status.total > 0
    ? Math.floor(status.received / status.total * 100) : null;
  return <>
    <p className={failed || status.state === "check_failed" ? "feedback error" : undefined}>
      <span role="status">{sentence}</span>
      {percent !== null && <span> {textes[language].percent(percent)}</span>}
    </p>
    {status.state === "available" && status.refused && <p>{labels.refused(status.version)}</p>}
    {status.state === "downloading" && <progress aria-hidden="true" max={status.total} value={status.received} />}
    {status.state === "preparing" && <progress aria-hidden="true" />}
    {status.state === "available" && <div className="result-actions">
      <button type="button" className="button primary" onClick={update.download}>{labels.install}</button>
      {later && <button type="button" className="button" onClick={update.dismiss}>{labels.later}</button>}
    </div>}
    {(status.state === "downloading" || status.state === "preparing") && <div className="result-actions">
      <button type="button" className="button" disabled={cancelling} onClick={update.cancel}>{textes[language].cancel}</button>
    </div>}
    {failed && failed !== "not_writable" && <div className="result-actions">
      <button type="button" className="button" onClick={update.download}>{labels.retry}</button>
    </div>}
  </>;
}

/** Never a dialog, and it never takes the focus. */
export function UpdateBanner({ update, language }: { update: Update; language: Language }) {
  const { status, dismissed } = update;
  const shown = status.state === "available" ? dismissed !== status.version
    : ["downloading", "preparing", "ready", "failed"].includes(status.state);
  // The live region stays, so that what appears in it is announced.
  return <section className={shown ? "update-banner" : "update-banner empty"} aria-label={textes[language].update.title}>
    {shown ? <UpdateState update={update} language={language} later /> : <p><span role="status" /></p>}
  </section>;
}

export function UpdateSettings({ update, language }: { update: Update; language: Language }) {
  const labels = textes[language].update;
  const { status } = update;
  return <section className="update-settings" aria-label={labels.title}>
    <h2>{labels.title}</h2>
    <label><input type="checkbox" checked={status.check_at_startup}
      onChange={(event) => update.setCheckAtStartup(event.target.checked)} /> {labels.atStartup}</label>
    <p className="case-meta">{labels.atStartupNote}</p>
    {update.saveFailed && <p className="feedback error" role="alert">{labels.saveFailed}</p>}
    <UpdateState update={update} language={language} />
    {status.state !== "ready" && <div className="result-actions">
      <button type="button" className="button" disabled={["checking", "downloading", "preparing"].includes(status.state)}
        onClick={update.check}>{labels.checkNow}</button>
    </div>}
  </section>;
}
