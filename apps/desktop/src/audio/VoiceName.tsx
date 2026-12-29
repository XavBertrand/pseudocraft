import { useEffect, useRef, useState } from "react";
import type { AudioText } from "./texts";

/** The name of a voice: a click renames it everywhere. */
export function VoiceName({ t, voice, label, onRename }: {
  t: AudioText;
  voice: number;
  label: string;
  onRename: (voice: number, name: string) => void;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const back = useRef(false);
  const open = typed !== null;
  useEffect(() => {
    if (open) field.current?.select();
    else if (back.current) button.current?.focus();
    back.current = false;
  }, [open]);

  if (typed === null) {
    return <button ref={button} type="button" className="audio-voice" title={t.rename(label)}
      aria-label={t.rename(label)} onClick={() => setTyped(label === t.speaker(voice) ? "" : label)}>
      {label}
    </button>;
  }
  const close = () => setTyped(null);
  return <input ref={field} type="text" className="audio-voice-field" value={typed} autoFocus autoComplete="off"
    spellCheck={false} aria-label={t.voiceName(voice)} placeholder={t.speaker(voice)}
    onChange={(event) => { setTyped(event.target.value); onRename(voice, event.target.value); }}
    onBlur={close}
    onKeyDown={(event) => {
      if (event.key !== "Enter" && event.key !== "Escape") return;
      // Escape must not close the whole reading.
      event.preventDefault();
      event.stopPropagation();
      back.current = true;
      close();
    }} />;
}
