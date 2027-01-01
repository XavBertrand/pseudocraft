import { Play, Square } from "lucide-react";
import { memo } from "react";
import type { Block } from "./draft";
import type { AudioText } from "./texts";
import { clock } from "./time";
import { VoiceName, type Others } from "./VoiceName";

export type Listening = "waiting" | "playing" | null;

/** The text with the names written for the user lightly underlined. */
function underlined({ text, marks }: Block) {
  let from = 0;
  const parts = marks.filter((mark) => mark.state === "written").flatMap((mark) => {
    const before = text.slice(from, mark.start);
    from = mark.end;
    return [before, <u key={mark.start} className="audio-name">{text.slice(mark.start, mark.end)}</u>];
  });
  return parts.length ? [...parts, text.slice(from)] : text;
}

/**
 * A paragraph as it is read: no field, no tool. Listening stays at hand, and a
 * click on the text opens its correction. Redrawn only when it changes.
 */
export const ParagraphRow = memo(function ParagraphRow({ t, block, turn, listening, others, onOpen, onListen, onRename, onNamed, onSame }: {
  t: AudioText;
  block: Block;
  /** The voice which starts to speak here; `null` goes on with the previous one. */
  turn: string | null;
  listening: Listening;
  onOpen: (key: number) => void;
  onListen: (key: number | null) => void;
  onRename: (voice: number, name: string) => void;
  others: Others;
  onNamed: (voice: number) => void;
  onSame: (voice: number, as: number) => void;
}) {
  const time = clock(block.startMs);
  const missing = block.gap && !block.text.trim();
  return <li className={turn === null ? "audio-goes-on" : undefined} data-listening={listening ?? undefined}>
    {turn !== null && <div className="audio-turn">
      {block.voice === null ? <strong>{turn}</strong>
        : <VoiceName t={t} voice={block.voice} label={turn} others={others} onRename={onRename}
          onNamed={onNamed} onSame={onSame} />}
      <time>{time}</time>
    </div>}
    <div className="audio-line">
      <button type="button" className="audio-listen" aria-pressed={listening !== null}
        aria-label={listening ? t.stop : t.listen(time)} onClick={() => onListen(listening ? null : block.key)}>
        {listening ? <Square size={14} aria-hidden="true" /> : <Play size={14} aria-hidden="true" />}
      </button>
      <button type="button" className="audio-text" data-key={block.key} onClick={() => onOpen(block.key)}>
        {missing ? <mark>{t.missing}</mark> : underlined(block)}
        {block.uncertain && <> <mark className="audio-uncertain">{t.uncertain}</mark></>}
      </button>
    </div>
    {listening === "waiting" && <p className="audio-hint" role="status">{t.preparing}</p>}
  </li>;
});
