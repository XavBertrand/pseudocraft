import { useState } from "react";
import type { Block, Change } from "./draft";
import type { Mark } from "./spelling";
import type { AudioText } from "./texts";

type Pair = { heard: string; name: string; keys: number[] };

/** Every place of each pair, in the order it first comes. */
function pairs(blocks: Block[], state: Mark["state"]): Pair[] {
  const found = new Map<string, Pair>();
  for (const block of blocks) {
    for (const mark of block.marks.filter((mark) => mark.state === state)) {
      const id = `${mark.heard}\n${mark.name}`;
      const pair = found.get(id) ?? { heard: mark.heard, name: mark.name, keys: [] };
      pair.keys.push(block.key);
      found.set(id, pair);
    }
  }
  return [...found.values()];
}

/** What was done with the names expected, above the transcript. */
export function NameSpellings({ t, blocks, change, onShow }: {
  t: AudioText;
  blocks: Block[];
  change: (action: Change) => void;
  /** Shows a paragraph and lets it be heard. */
  onShow: (key: number) => void;
}) {
  // Each click on a name goes to its next place.
  const [seen, setSeen] = useState<Record<string, number>>({});
  const written = pairs(blocks, "written");
  const proposed = pairs(blocks, "proposed");
  if (!written.length && !proposed.length) return null;

  const row = ({ heard, name, keys }: Pair, actions: [string, "undo" | "write" | "leave"][]) => {
    const id = `${heard}\n${name}`;
    return <li key={id}>
      <button type="button" className="text-button" title={t.showName(heard)} onClick={() => {
        const at = (seen[id] ?? 0) % keys.length;
        setSeen({ ...seen, [id]: at + 1 });
        onShow(keys[at]);
      }}>{heard} → {name}</button> <span>({t.times(keys.length)})</span>
      {actions.map(([label, answer]) => <button key={answer} type="button" className="button"
        onClick={() => change({ type: "spelling", heard, name, answer })}>{label}</button>)}
    </li>;
  };

  return <details className="audio-names" open>
    <summary>{written.length ? t.written : t.proposed}</summary>
    {written.length > 0 && <ul>{written.map((pair) => row(pair, [[t.undoName, "undo"]]))}</ul>}
    {proposed.length > 0 && <>
      {written.length > 0 && <p>{t.proposed}</p>}
      <ul>{proposed.map((pair) => row(pair, [[t.writeName, "write"], [t.leaveName, "leave"]]))}</ul>
    </>}
  </details>;
}
