// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { IdentityMap, type MapAlias, type MapRow } from "./IdentityMap";
import { ReviewSplit } from "./ReviewSplit";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const noop = () => undefined;
const target = { kind: "existing", group: 0 } as const;

it("resizes by dragging and keyboard without remounting scroll panes or graph", () => {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(() =>
    ({ width: 900 } as DOMRect));
  const split = (expanded: "source" | "map" | null) => <ReviewSplit expanded={expanded} english={false}>
    <div>Controls</div>
    <div data-testid="source-pane">Original</div>
    <div data-testid="map-pane"><svg data-testid="graph" preserveAspectRatio="none" /></div>
  </ReviewSplit>;
  const { rerender } = render(split(null));
  const handle = screen.getByRole("separator", { name: "Largeur du document original" });
  const source = screen.getByTestId("source-pane");
  const map = screen.getByTestId("map-pane");
  const graph = screen.getByTestId("graph");
  source.scrollTop = 42;
  map.scrollTop = 80;
  const before = Number(handle.getAttribute("aria-valuenow"));
  fireEvent.keyDown(handle, { key: "ArrowRight", shiftKey: true });
  expect(Number(handle.getAttribute("aria-valuenow"))).toBeGreaterThan(before);
  fireEvent.keyDown(handle, { key: "End" });
  expect(handle.getAttribute("aria-valuenow")).toBe(handle.getAttribute("aria-valuemax"));
  fireEvent.keyDown(handle, { key: "Home" });
  expect(handle.getAttribute("aria-valuenow")).toBe(handle.getAttribute("aria-valuemin"));

  const capture = vi.fn();
  Object.defineProperty(handle, "setPointerCapture", { value: capture });
  function pointer(type: string, pointerId: number, clientX: number) {
    const event = new MouseEvent(type, { bubbles: true, clientX, button: 0 });
    Object.defineProperty(event, "pointerId", { value: pointerId });
    fireEvent(handle, event);
  }
  pointer("pointerdown", 7, 240);
  expect(capture).toHaveBeenCalledWith(7);
  pointer("pointermove", 8, 320);
  expect(handle.getAttribute("aria-valuenow")).toBe(handle.getAttribute("aria-valuemin"));
  pointer("pointermove", 7, 600);
  expect(handle.getAttribute("aria-valuenow")).toBe(handle.getAttribute("aria-valuemax"));
  pointer("pointercancel", 7, 600);
  pointer("pointermove", 7, 260);
  expect(handle.getAttribute("aria-valuenow")).toBe(handle.getAttribute("aria-valuemax"));
  expect(screen.getByTestId("source-pane")).toBe(source);
  expect(screen.getByTestId("map-pane")).toBe(map);
  expect(screen.getByTestId("graph")).toBe(graph);
  expect(source.scrollTop).toBe(42);
  expect(map.scrollTop).toBe(80);
  rerender(split("map"));
  expect(screen.queryByRole("separator")).toBeNull();
  rerender(split(null));
  expect(screen.getByRole("separator").getAttribute("aria-valuenow")).toBe(handle.getAttribute("aria-valuemax"));
});

it("updates the fixed excerpt by hover, resets its own scroll only, and keeps a pinned mention", () => {
  const aliases: MapAlias[] = [{ label: "Alias", target, category: "person" }];
  const first = "A".repeat(220);
  const second = "Brève mention B";
  const text = `${first} Alpha\n${"lignes voisines\n".repeat(4)}${second} Bêta\nDernière ligne`;
  const rows: MapRow[] = ["Alpha", "Bêta"].map((value, i) => {
    const start = text.indexOf(value);
    return { key: String(i), span: { start, end: start + value.length }, category: "person",
      value, units: [start, start + value.length], target, status: "automatic" };
  });
  const focusMention = vi.fn();
  const { container } = render(<IdentityMap rows={rows} aliases={aliases} text={text}
    disabled={false} english={false} undo={false} redo={false}
    onUndo={noop} onRedo={noop} onLink={noop} onExclude={noop} onRestore={noop} onAdd={noop}
    onAddBatch={noop} onOriginal={noop} onAlias={noop} onFocusMention={focusMention} onDecisions={noop} onOther={noop} />);
  const region = screen.getByRole("region", { name: "Extrait du document original" });
  const alpha = screen.getByRole("button", { name: /^Alpha/ });
  const beta = screen.getByRole("button", { name: /^Bêta/ });
  const getMark = () => within(region).getByText(/Alpha|Bêta/, { selector: "mark" }).textContent;
  fireEvent.mouseEnter(alpha);
  expect(getMark()).toBe("Alpha");
  container.scrollTop = 58;
  region.scrollTop = 50;
  fireEvent.mouseEnter(beta);
  expect(focusMention).toHaveBeenLastCalledWith("1", false);
  expect(getMark()).toBe("Bêta");
  expect(region.scrollTop).toBe(0);
  expect(container.scrollTop).toBe(58);
  fireEvent.click(screen.getByRole("button", { name: "Épingler" }));
  region.scrollTop = 29;
  fireEvent.mouseLeave(beta);
  fireEvent.mouseEnter(alpha);
  expect(getMark()).toBe("Bêta");
  expect(region.scrollTop).toBe(29);
  fireEvent.click(screen.getByRole("button", { name: "Désépingler" }));
  expect(getMark()).toBe("Alpha");
  expect(region.scrollTop).toBe(0);
});
