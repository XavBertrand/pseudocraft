export interface ReadingProgressProps {
  label: string;
  /** A whole number below 100. Absent while the amount of work is unknown. */
  percent?: number;
  /** The percentage as written in the user's language. */
  written?: string;
  elapsed?: number;
  cancel: string;
  cancelling: boolean;
  onCancel: () => void;
}

export function ReadingProgress({ label, percent, written, elapsed, cancel, cancelling, onCancel }: ReadingProgressProps) {
  return <div role="status" className="reading-progress">
    <progress aria-label={label} {...(percent === undefined ? undefined : { max: 100, value: percent })} />
    <p>{label}
      {written && <span> {written}</span>}
      {elapsed !== undefined && <span> · {Math.floor(elapsed / 60)} min {elapsed % 60} s</span>}
    </p>
    <button type="button" className="button" disabled={cancelling} onClick={onCancel}>{cancel}</button>
  </div>;
}
