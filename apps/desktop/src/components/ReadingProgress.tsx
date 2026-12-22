export interface ReadingProgressProps {
  label: string;
  /** Absent while the amount of work is unknown. */
  value?: { max: number; value: number };
  unit: string;
  device?: string;
  elapsed?: number;
  retry?: string;
  cancel: string;
  cancelling: boolean;
  onCancel: () => void;
}

export function ReadingProgress({ label, value, unit, device, elapsed, retry, cancel, cancelling, onCancel }: ReadingProgressProps) {
  return <div role="status" className="reading-progress">
    <progress aria-label={label} {...value} />
    <p>{label}
      {value && <span> {value.value}/{value.max} {unit}</span>}
      {device && <span> · {device}</span>}
      {elapsed !== undefined && <span> · {Math.floor(elapsed / 60)} min {elapsed % 60} s</span>}
      {retry && <span> · {retry}</span>}
    </p>
    <button type="button" className="button" disabled={cancelling} onClick={onCancel}>{cancel}</button>
  </div>;
}
