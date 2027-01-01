import { memo, useEffect, useLayoutEffect, useMemo, useRef, type KeyboardEvent, type MouseEvent } from "react";
import type { TextesRevue } from "../../lib/textesRevue";
import { blocks, type Block, type Mark } from "../../review/view";

/** The word of the document which is pointed at. `seq` asks to scroll to it again. */
export interface Spot { from: number; seq: number }

const signature = (block: Block) => block.marks.map(mark =>
  `${mark.from}:${mark.to}:${mark.state}:${mark.category}:${mark.replacement}`).join("|");

const Piece = memo(function Piece({ text, block, texts }: { text: string; block: Block; texts: TextesRevue; sign: string }) {
  const content = [];
  let end = block.from;
  for (const mark of block.marks) {
    const written = text.slice(mark.from, mark.to);
    content.push(text.slice(end, mark.from));
    // Colour is never the only sign: the kind and the state are also said.
    const said = [mark.category && texts.kinds[mark.category], texts.states[mark.state]].filter(Boolean).join(", ");
    content.push(<span key={mark.from} data-from={mark.from} tabIndex={-1} role="button" title={said}
      className={`names-mark is-${mark.state}${mark.category ? ` of-${mark.category}` : ""}`}
      aria-description={said}>
      {mark.replacement ?? written}
    </span>);
    end = mark.to;
  }
  content.push(text.slice(end, block.to));
  return <div className="names-block">{content}</div>;
}, (before, after) => before.sign === after.sign && before.texts === after.texts && before.text === after.text
  && before.block.from === after.block.from && before.block.to === after.block.to);

/** The nearest mark at or before this place: overlapping words share one mark. */
export function markAt(root: ParentNode, from: number) {
  let found: HTMLElement | null = null;
  for (const element of root.querySelectorAll<HTMLElement>("[data-from]")) {
    if (Number(element.dataset.from) > from) break;
    found = element;
  }
  return found;
}

export function DocumentView({ text, marks, texts, spot, provisional, onOpen, onSelect }: {
  text: string;
  marks: Mark[];
  texts: TextesRevue;
  spot: Spot | null;
  /** A provisional copy can be read, never taken away. */
  provisional: boolean;
  onOpen(mark: Mark, element: HTMLElement): void;
  /** Text selected with the mouse, as string indices. Only where the original is shown. */
  onSelect?(from: number, to: number, at: DOMRect): void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const reachable = useRef<HTMLElement | null>(null);
  const pieces = useMemo(() => blocks(text, marks), [text, marks]);
  const byPlace = useMemo(() => new Map(marks.map(mark => [mark.from, mark])), [marks]);

  /** One word of the document is in the tab order; arrows move from it. */
  function reach(element: HTMLElement | null) {
    if (reachable.current && reachable.current !== element) reachable.current.tabIndex = -1;
    if (element) element.tabIndex = 0;
    reachable.current = element;
  }
  useLayoutEffect(() => {
    const here = root.current!;
    here.querySelector("[data-here]")?.removeAttribute("data-here");
    const pointed = spot ? markAt(here, spot.from) : null;
    pointed?.setAttribute("data-here", "");
    reach(pointed ?? (reachable.current?.isConnected ? reachable.current : here.querySelector<HTMLElement>("[data-from]")));
  });
  useEffect(() => {
    if (spot) markAt(root.current!, spot.from)?.scrollIntoView?.({ block: "center" });
  }, [spot?.seq]);

  function open(element: HTMLElement) {
    const mark = byPlace.get(Number(element.dataset.from));
    if (mark) { reach(element); onOpen(mark, element); }
  }
  function click(event: MouseEvent) {
    const element = (event.target as HTMLElement).closest<HTMLElement>("[data-from]");
    if (element && window.getSelection()?.isCollapsed !== false) open(element);
  }
  /** The pieces write the text exactly, so a place in them is a length. */
  function select() {
    const selection = window.getSelection();
    if (!onSelect || !selection || selection.isCollapsed || !selection.rangeCount) return;
    const range = selection.getRangeAt(0), here = root.current!;
    if (!here.contains(range.startContainer) || !here.contains(range.endContainer)) return;
    const before = document.createRange();
    before.selectNodeContents(here);
    before.setEnd(range.startContainer, range.startOffset);
    const from = before.toString().length;
    onSelect(from, from + range.toString().length, range.getBoundingClientRect?.() ?? here.getBoundingClientRect());
  }
  function key(event: KeyboardEvent) {
    const element = (event.target as HTMLElement).closest<HTMLElement>("[data-from]");
    if (!element) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      open(element);
    } else if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
      event.preventDefault();
      const all = [...root.current!.querySelectorAll<HTMLElement>("[data-from]")];
      const next = all[all.indexOf(element) + (event.key === "ArrowRight" ? 1 : -1)];
      if (next) { reach(next); next.focus(); }
    }
  }

  return <div ref={root} className={`names-text${provisional ? " provisional" : ""}`} onClick={click} onKeyDown={key} onMouseUp={select}
    aria-describedby="names-keys" onCopy={provisional ? event => event.preventDefault() : undefined}>
    {pieces.map(block => <Piece key={block.from} text={text} block={block} texts={texts} sign={signature(block)} />)}
  </div>;
}
