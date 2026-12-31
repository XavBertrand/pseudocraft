import { Play, Square } from "lucide-react";
import { useEffect, useRef } from "react";
import type { Block, Change } from "./draft";
import type { Listening } from "./ParagraphRow";
import type { AudioText } from "./texts";
import { clock } from "./time";

export type VoiceOption = { value: string; label: string };

/** The one paragraph being corrected, with its tools. */
export function ParagraphEditor({ t, block, voices, previous, listening, select, change, onListen, onClose }: {
  t: AudioText;
  block: Block;
  voices: VoiceOption[];
  /** The paragraph this one may be joined to. */
  previous: number | null;
  listening: Listening;
  change: (action: Change) => void;
  /** A word to have selected when the field opens. */
  select?: string;
  onListen: (key: number | null) => void;
  /** `open` names the paragraph to go on with; `focus` whether to go back to the text. */
  onClose: (open: number | null, focus: boolean) => void;
}) {
  const box = useRef<HTMLLIElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const time = clock(block.startMs);

  useEffect(() => {
    field.current?.focus();
    const at = select ? block.text.indexOf(select) : -1;
    if (at >= 0) field.current?.setSelectionRange(at, at + select!.length);
    // Once, as it opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // A click anywhere else, or tabbing out, closes; what was typed is already
  // kept. Not on losing focus: the text would move before the click lands.
  useEffect(() => {
    const outside = (event: MouseEvent) => {
      const target = event.target as Node;
      // The click which opened this one, or removed what was clicked, is not outside.
      if (target.isConnected && !box.current?.contains(target)) onClose(null, false);
    };
    const tabbed = (event: KeyboardEvent) => {
      if (event.key === "Tab" && !box.current?.contains(document.activeElement)) onClose(null, false);
    };
    document.addEventListener("click", outside);
    document.addEventListener("keyup", tabbed);
    return () => {
      document.removeEventListener("click", outside);
      document.removeEventListener("keyup", tabbed);
    };
  }, [onClose]);

  return <li ref={box} className="audio-editor" aria-label={t.correction(time)} data-listening={listening ?? undefined}
    onKeyDown={(event) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      onClose(null, true);
    }}>
    <div className="audio-turn">
      <button type="button" className="audio-listen" aria-pressed={listening !== null}
        aria-label={listening ? t.stop : t.listen(time)} onClick={() => onListen(listening ? null : block.key)}>
        {listening ? <Square size={14} aria-hidden="true" /> : <Play size={14} aria-hidden="true" />}
      </button>
      <time>{time}</time>
      <select value={block.voice ?? ""} aria-label={t.voiceAt(time)} onChange={(event) => {
        const value = event.target.value;
        change({ type: "voice", key: block.key, voice: value === "new" ? "new" : value ? Number(value) : null });
      }}>
        {voices.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
      </select>
      {block.uncertain && <button type="button" className="button" onClick={() => {
        change({ type: "voice", key: block.key, voice: block.voice });
        field.current?.focus();
      }}>{t.rightVoice}</button>}
      {listening === "waiting" && <span role="status">{t.preparing}</span>}
    </div>
    {block.gap && <p className="audio-hint">{!block.text.trim() && <><mark>{t.missing}</mark> </>}{t.missingNote}</p>}
    <textarea ref={field} value={block.text} rows={1} spellCheck lang="fr"
      aria-label={block.gap ? t.missingText(time) : t.text(time)}
      onChange={(event) => change({ type: "text", key: block.key, text: event.target.value, at: Date.now() })} />
    <div className="audio-tools">
      {!block.gap && <button type="button" className="button" onClick={() => {
        change({ type: "split", key: block.key, at: field.current?.selectionStart ?? 0 });
        field.current?.focus();
      }}>{t.splitShort}</button>}
      {previous !== null && <button type="button" className="button" onClick={() => {
        change({ type: "merge", key: block.key });
        onClose(previous, false);
      }}>{t.mergeShort}</button>}
    </div>
  </li>;
}
