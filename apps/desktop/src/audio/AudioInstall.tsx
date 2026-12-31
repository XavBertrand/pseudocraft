import { Dialog } from "./Dialog";
import type { AudioText } from "./texts";

/** Asked before the names when transcription is not installed yet. Nothing is
 * fetched until the button is pressed. */
export function AudioInstall({ t, bytes, progress, error, onInstall, onStop, onCancel }: {
  t: AudioText;
  bytes: number;
  /** An installation is running, started here or elsewhere. */
  progress: { received: number; total: number } | null;
  error: string | null;
  onInstall: () => void;
  onStop: () => void;
  onCancel: () => void;
}) {
  return <Dialog title={t.recording} className="audio-setup" onClose={onCancel}>
    {progress ? <>
      <p role="status">{t.installing}</p>
      <progress aria-label={t.installing}
        {...(progress.total ? { value: progress.received, max: progress.total } : {})} />
      {progress.total > 0 && <p>{t.megabytes(progress.received)} / {t.megabytes(progress.total)}</p>}
    </> : <p>{t.installNeeded(t.megabytes(bytes))}</p>}
    {error && <p className="feedback error" role="alert">{error}</p>}
    <div className="audio-actions">
      {progress
        ? <button type="button" className="button" onClick={onStop}>{t.cancel}</button>
        : <>
          <button type="button" className="button primary" onClick={onInstall}>{t.install}</button>
          <button type="button" className="button" onClick={onCancel}>{t.cancel}</button>
        </>}
    </div>
  </Dialog>;
}
