import { Play, Square } from "lucide-react";
import { memo, useRef } from "react";
import type { Block, Change } from "./draft";
import type { AudioText } from "./texts";
import { clock } from "./time";

export type VoiceOption = { value: string; label: string };

/** One paragraph. Redrawn only when something of its own changes. */
export const ParagraphRow = memo(function ParagraphRow({ t, block, voices, joinable, listening, change, onListen }: {
  t: AudioText;
  block: Block;
  voices: VoiceOption[];
  joinable: boolean;
  /** Whether this paragraph is being heard, or about to be. */
  listening: "waiting" | "playing" | null;
  change: (action: Change) => void;
  onListen: (key: number | null) => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  const time = clock(block.startMs);
  return <li className={block.gap && !block.text.trim() ? "audio-missing" : undefined}>
    <div className="audio-turn">
      <button type="button" className="button audio-listen" aria-pressed={listening !== null}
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
      {block.uncertain && <span className="audio-uncertain">{t.uncertain}</span>}
      {listening === "waiting" && <span role="status">{t.preparing}</span>}
      <span className="audio-tools">
        {!block.gap && <button type="button" className="button" aria-label={t.split(time)}
          onClick={() => change({ type: "split", key: block.key, at: field.current?.selectionStart ?? 0 })}>
          {t.splitShort}
        </button>}
        {joinable && <button type="button" className="button" aria-label={t.merge(time)}
          onClick={() => change({ type: "merge", key: block.key })}>{t.mergeShort}</button>}
      </span>
    </div>
    {block.gap && !block.text.trim() && <p><mark>{t.missing}</mark> {t.missingNote}</p>}
    <textarea ref={field} value={block.text} rows={1} spellCheck lang="fr"
      aria-label={block.gap ? t.missingText(time) : t.text(time)}
      onChange={(event) => change({ type: "text", key: block.key, text: event.target.value, at: Date.now() })} />
  </li>;
});
