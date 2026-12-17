import { useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";

const leftMin = 240;
const rightMin = 360;
const divider = 18;

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);

export function ReviewSplit({ expanded, english, children: [controls, source, map] }: {
  expanded: "source" | "map" | null;
  english: boolean;
  children: [ReactNode, ReactNode, ReactNode];
}) {
  const panel = useRef<HTMLDivElement>(null);
  const sourceId = useId();
  const drag = useRef<{ id: number; pointerX: number; width: number } | null>(null);
  const [dimensions, setDimensions] = useState(0);
  const [ratio, setRatio] = useState(.39);
  const [resizing, setResizing] = useState(false);

  useLayoutEffect(() => {
    const element = panel.current;
    if (!element) return;
    const measure = () => setDimensions(element.getBoundingClientRect().width);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const available = dimensions - divider;
  const max = Math.max(leftMin, available - rightMin);
  const width = Math.round(clamp(available * ratio, leftMin, max));
  const canResize = available >= leftMin + rightMin && !expanded;
  useLayoutEffect(() => {
    if (!canResize && drag.current) {
      drag.current = null;
      setResizing(false);
    }
  }, [canResize]);
  const percent = (pixels: number) => available > 0 ? Math.round(100 * pixels / available) : 0;
  const update = (pixels: number) => {
    if (canResize && available > 0) setRatio(clamp(pixels, leftMin, max) / available);
  };
  const finish = (id: number) => {
    if (drag.current?.id !== id) return;
    drag.current = null;
    setResizing(false);
  };

  return <div className="review-split-shell">
    <div ref={panel} className={`review-split ${expanded ? `review-split-${expanded}` : ""}`}
      data-resizing={resizing ? "true" : undefined}
      style={{
        "--review-source-width": dimensions > 0 ? `${width}px` : "39%",
        "--review-divider-width": `${divider}px`,
      } as CSSProperties}>
      {controls}
      <div className="review-split-source-slot" id={sourceId} hidden={expanded === "map"}>{source}</div>
      {canResize && <div role="separator" aria-orientation="vertical" aria-controls={sourceId}
        aria-label={english ? "Original document width" : "Largeur du document original"}
        aria-valuemin={percent(leftMin)} aria-valuemax={percent(max)} aria-valuenow={percent(width)}
        aria-valuetext={english ? `${percent(width)}% for the original document` : `${percent(width)} % pour le document original`}
        tabIndex={0} className="review-split-divider"
        onPointerDown={(event) => {
          if (event.button !== 0 || drag.current) return;
          event.currentTarget.focus({ preventScroll: true });
          event.currentTarget.setPointerCapture(event.pointerId);
          drag.current = { id: event.pointerId, pointerX: event.clientX, width };
          setResizing(true);
          event.preventDefault();
        }}
        onPointerMove={(event) => {
          const start = drag.current;
          if (start?.id === event.pointerId) update(start.width + event.clientX - start.pointerX);
        }}
        onPointerUp={(event) => finish(event.pointerId)}
        onPointerCancel={(event) => finish(event.pointerId)}
        onLostPointerCapture={(event) => finish(event.pointerId)}
        onKeyDown={(event) => {
          const step = event.shiftKey ? 40 : 10;
          const next = ({ ArrowLeft: width - step, ArrowRight: width + step, Home: leftMin, End: max } as Record<string, number>)[event.key];
          if (typeof next !== "number") return;
          event.preventDefault();
          update(next);
        }} />}
      {map}
    </div>
  </div>;
}
