import { useEffect, useRef, useState } from "react";
import type { AudioText } from "./texts";

/** The other voices, as they are called. */
export type Others = () => { voice: number; label: string }[];

/** Says that a voice is the same person as another one. */
export function SamePerson({ t, voice, others, onSame }: {
  t: AudioText;
  voice: number;
  others: ReturnType<Others>;
  onSame: (voice: number, as: number) => void;
}) {
  const rest = others.filter((other) => other.voice !== voice);
  return rest.length === 0 ? null : <select className="audio-same" value="" aria-label={t.sameAsFor(voice)}
    onChange={(event) => onSame(voice, Number(event.target.value))}>
    <option value="" disabled>{t.sameAs}</option>
    {rest.map((other) => <option key={other.voice} value={other.voice}>{other.label}</option>)}
  </select>;
}

/** The name of a voice: a click renames it everywhere. */
export function VoiceName({ t, voice, label, others, onRename, onNamed, onSame }: {
  t: AudioText;
  voice: number;
  label: string;
  others: Others;
  onRename: (voice: number, name: string) => void;
  /** The name is written: it may be that of another voice. */
  onNamed: (voice: number) => void;
  onSame: (voice: number, as: number) => void;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const back = useRef(false);
  const written = useRef(false);
  const open = typed !== null;
  useEffect(() => {
    if (open) field.current?.select();
    else if (back.current) button.current?.focus();
    back.current = false;
  }, [open]);

  if (typed === null) {
    return <button ref={button} type="button" className="audio-voice" title={t.rename(label)}
      aria-label={t.rename(label)} onClick={() => {
        written.current = false;
        setTyped(label === t.speaker(voice) ? "" : label);
      }}>
      {label}
    </button>;
  }
  const close = () => {
    setTyped(null);
    if (written.current) onNamed(voice);
    written.current = false;
  };
  return <span className="audio-voice-edit" onBlur={(event) => {
    // Going from the field to the list stays in this.
    if (!event.currentTarget.contains(event.relatedTarget)) close();
  }} onKeyDown={(event) => {
    if (event.key !== "Escape" && (event.key !== "Enter" || event.target !== field.current)) return;
    // Escape must not close the whole reading.
    event.preventDefault();
    event.stopPropagation();
    back.current = true;
    close();
  }}>
    <input ref={field} type="text" className="audio-voice-field" value={typed} autoFocus autoComplete="off"
      spellCheck={false} aria-label={t.voiceName(voice)} placeholder={t.speaker(voice)}
      onChange={(event) => {
        written.current = true;
        setTyped(event.target.value);
        onRename(voice, event.target.value);
      }} />
    <SamePerson t={t} voice={voice} others={others()} onSame={(from, as) => {
      written.current = false;
      setTyped(null);
      onSame(from, as);
    }} />
  </span>;
}
