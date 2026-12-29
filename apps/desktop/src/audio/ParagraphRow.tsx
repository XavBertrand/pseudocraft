import { Play, Square } from "lucide-react";
import { memo } from "react";
import type { Block } from "./draft";
import type { AudioText } from "./texts";
import { clock } from "./time";
import { VoiceName } from "./VoiceName";

export type Listening = "waiting" | "playing" | null;

/**
 * A paragraph as it is read: no field, no tool. Listening stays at hand, and a
 * click on the text opens its correction. Redrawn only when it changes.
 */
export const ParagraphRow = memo(function ParagraphRow({ t, block, turn, listening, onOpen, onListen, onRename }: {
  t: AudioText;
  block: Block;
  /** The voice which starts to speak here; `null` goes on with the previous one. */
  turn: string | null;
  listening: Listening;
  onOpen: (key: number) => void;
  onListen: (key: number | null) => void;
  onRename: (voice: number, name: string) => void;
}) {
  const time = clock(block.startMs);
  const missing = block.gap && !block.text.trim();
  return <li className={turn === null ? "audio-goes-on" : undefined} data-listening={listening ?? undefined}>
    {turn !== null && <div className="audio-turn">
      {block.voice === null ? <strong>{turn}</strong>
        : <VoiceName t={t} voice={block.voice} label={turn} onRename={onRename} />}
      <time>{time}</time>
    </div>}
    <div className="audio-line">
      <button type="button" className="audio-listen" aria-pressed={listening !== null}
        aria-label={listening ? t.stop : t.listen(time)} onClick={() => onListen(listening ? null : block.key)}>
        {listening ? <Square size={14} aria-hidden="true" /> : <Play size={14} aria-hidden="true" />}
      </button>
      <button type="button" className="audio-text" data-key={block.key} onClick={() => onOpen(block.key)}>
        {missing ? <mark>{t.missing}</mark> : block.text}
        {block.uncertain && <> <mark className="audio-uncertain">{t.uncertain}</mark></>}
      </button>
    </div>
    {listening === "waiting" && <p className="audio-hint" role="status">{t.preparing}</p>}
  </li>;
});
