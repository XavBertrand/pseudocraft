// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { IdentityMap, type MapAlias, type MapRow } from "./IdentityMap";
import { categories } from "../types/workspace";

afterEach(cleanup);
const noop = () => undefined;
const first = { kind: "existing", group: 0 } as const;
const second = { kind: "existing", group: 1 } as const;
const other = { kind: "existing", group: 2 } as const;
const text = "Lina Maya Morgan puis Lyon Octobre";
const row = (index: number, value: string, category: MapRow["category"], target: MapRow["target"], replacement: string): MapRow => {
  const start = text.indexOf(value);
  return { key: String(index), span: { start, end: start + value.length }, units: [start, start + value.length],
    category, value, target, replacement, status: "automatic", exportState: "active",
    canLink: true, canReclassify: true, canMergeFragments: true };
};
const rows = [
  row(0, "Lina", "person", first, "Élise"), row(1, "Maya", "person", second, "Martin"),
  row(2, "Morgan", "person", first, "Mirot"), row(3, "Lyon", "location", other, "Alizé"),
  { ...row(4, "Octobre", "date", undefined, "Novembre"), canLink: false, canReclassify: false, canMergeFragments: false },
];
const aliases: MapAlias[] = [
  { target: first, label: "Élise Mirot", original: "Lina Morgan", category: "person" },
  { target: second, label: "Martin Borel", original: "Maya Prisme", category: "person" },
  { target: other, label: "Alizé", original: "Lyon", category: "location" },
];
function setup() {
  const operations = {
    onLink: vi.fn(), onDetach: vi.fn(), onReclassify: vi.fn(), onMergeFragments: vi.fn(), onCanonical: vi.fn(),
  };
  render(<IdentityMap aliases={aliases} rows={rows} text={text} disabled={false} english={false}
    undo={false} redo={false} onUndo={noop} onRedo={noop} onExclude={noop} onRestore={noop} onAdd={noop}
    onAddBatch={noop} onOriginal={noop} onAlias={noop} onFocusMention={noop} categoryLabels={categories} {...operations} />);
  const map = within(screen.getByRole("region", {name: "Carte des identités"}));
  const mention = (value: string) => map.getByRole("button", { name: new RegExp(`^${value}\\s*Auto`) });
  return { operations, map, mention };
}
it("groups all explicitly selected rows by searching real names first and excluding incompatible identities", () => {
  const { operations, map, mention } = setup();
  const firstGroup = mention("Lina").closest(".identity-map-group")!;
  expect(within(firstGroup as HTMLElement).queryByText("Lina Morgan", {selector: "strong"})).toBeNull();
  expect(within(firstGroup as HTMLElement).getByText("Élise Mirot", {selector: "strong"})).toBeTruthy();
  expect(mention("Lina").title).toBe("Lina → Élise");
  fireEvent.click(mention("Lina"));
  fireEvent.click(mention("Morgan"), { ctrlKey: true });
  fireEvent.click(map.getByRole("button", { name: "Associer à une autre identité" }));
  const search = map.getByRole("searchbox", { name: "Rechercher une identité" });
  const picker = within(search.closest(".identity-target-picker") as HTMLElement);
  expect(picker.queryByText("Lyon")).toBeNull();
  fireEvent.change(search, { target: { value: "Prisme" } });
  expect(picker.queryByText("Lina Morgan")).toBeNull();
  fireEvent.click(picker.getByRole("button", { name: /Maya Prisme.*Martin Borel/ }));
  expect(operations.onLink).toHaveBeenCalledExactlyOnceWith([rows[0], rows[2]], second);
});
it("drops a single occurrence on another original without moving its former group", () => {
  const { operations, mention } = setup();
  const data = new Map<string, string>();
  const dataTransfer = { setData: (key: string, value: string) => data.set(key, value), getData: (key: string) => data.get(key) };
  fireEvent.dragStart(mention("Lina"), { dataTransfer });
  fireEvent.dragOver(mention("Maya"), { dataTransfer });
  fireEvent.drop(mention("Maya"), { dataTransfer });
  expect(operations.onLink).toHaveBeenCalledExactlyOnceWith([rows[0]], second);
});
it("drops the full selection only when the dragged occurrence is selected", () => {
  const { operations, mention } = setup();
  fireEvent.click(mention("Lina"));
  fireEvent.click(mention("Morgan"), { ctrlKey: true });
  const data = new Map<string, string>();
  const dataTransfer = { setData: (key: string, value: string) => data.set(key, value), getData: (key: string) => data.get(key) };
  fireEvent.dragStart(mention("Lina"), { dataTransfer });
  fireEvent.drop(mention("Maya"), { dataTransfer });
  expect(operations.onLink).toHaveBeenCalledExactlyOnceWith([rows[0], rows[2]], second);
});
it("groups existing selections explicitly, gates unrelated operations, and renames the real label", () => {
  const { operations, map, mention } = setup();
  const tools = () => within(map.getByRole("group", { name: "Actions sur les mentions sélectionnées" }));
  fireEvent.click(within(mention("Lina").closest("li")!).getByRole("button", { name: "Détails de l’identité" }));
  fireEvent.click(map.getAllByRole("button", { name: "Sélectionner le groupe : Lina Morgan" })[0]);
  expect(tools().getByRole("button", { name: "Fusionner les fragments" }).hasAttribute("disabled")).toBe(true);
  fireEvent.click(tools().getByRole("button", { name: "Dissocier" }));
  expect(operations.onDetach).toHaveBeenCalledExactlyOnceWith([rows[0], rows[2]]);
  fireEvent.click(mention("Lina"));
  fireEvent.click(mention("Maya"), { metaKey: true });
  fireEvent.click(tools().getByRole("button", { name: "Fusionner les fragments" }));
  expect(operations.onMergeFragments).toHaveBeenCalledExactlyOnceWith([rows[0], rows[1]]);
  expect(within(tools().getByLabelText("Changer la catégorie")).queryByRole("option", { name: "Date" })).toBeNull();
  fireEvent.change(tools().getByLabelText("Changer la catégorie"), { target: { value: "organization" } });
  fireEvent.click(tools().getByRole("button", { name: "Appliquer la catégorie" }));
  expect(operations.onReclassify).toHaveBeenCalledExactlyOnceWith([rows[0], rows[1]], "organization");
  fireEvent.click(within(mention("Maya").closest("li")!).getByRole("button", { name: "Détails de l’identité" }));
  fireEvent.click(map.getByRole("button", { name: "Renommer l’identité réelle : Maya Prisme" }));
  fireEvent.change(map.getByRole("textbox", { name: "Nom réel de l’identité" }), { target: { value: "Maya Témoin" } });
  fireEvent.click(map.getByRole("button", { name: "Valider" }));
  expect(operations.onCanonical).toHaveBeenCalledExactlyOnceWith(aliases[1], "Maya Témoin");
  expect(mention("Lyon").getAttribute("draggable")).toBe("true");
  expect(mention("Octobre").getAttribute("draggable")).toBe("false");
});
it("uses the last Ctrl-selected mention as the destination without opening search", () => {
  const { operations, map, mention } = setup();
  fireEvent.click(mention("Morgan"));
  fireEvent.click(mention("Lina"), { ctrlKey: true });
  fireEvent.click(mention("Maya"), { ctrlKey: true });
  expect(mention("Maya").closest("li")?.classList.contains("identity-row-destination")).toBe(true);
  expect(map.getByText("Destination : Maya")).toBeTruthy();
  fireEvent.click(map.getByRole("button", { name: "Regrouper" }));
  expect(map.queryByRole("searchbox", { name: "Rechercher une identité" })).toBeNull();
  expect(operations.onLink).toHaveBeenCalledExactlyOnceWith([rows[0], rows[2]], second);
});
it("routes a real pointer sequence without DataTransfer, with the selected batch", () => {
  const { operations, mention } = setup();
  fireEvent.click(mention("Lina"));
  fireEvent.click(mention("Morgan"), { ctrlKey: true });
  const hit = document.elementFromPoint;
  document.elementFromPoint = vi.fn(() => mention("Maya"));
  const signal = (target: Element | Window, name: string, clientX: number, buttons: number) => fireEvent(target,
    Object.assign(new Event(name, { bubbles: true, cancelable: true }), {
      isPrimary: true, pointerId: 7, pointerType: "mouse", clientX, clientY: 2, button: 0, buttons, ctrlKey: true,
    }));
  try {
    signal(mention("Lina"), "pointerdown", 10, 1);
    signal(window, "pointermove", 13, 1);
    expect(operations.onLink).not.toHaveBeenCalled();
    signal(window, "pointermove", 50, 1);
    expect(mention("Maya").closest("li")?.classList.contains("identity-drop-active")).toBe(true);
    signal(window, "pointerup", 50, 0);
    expect(operations.onLink).toHaveBeenCalledExactlyOnceWith([rows[0], rows[2]], second);
  } finally { document.elementFromPoint = hit; }
});

it("folds a large batch of repeats but keeps the same spelling under distinct owners separate", () => {
  const values = Array.from({ length: 350 }, () => "MARTEL");
  const source = values.join("\n");
  const synthetic = values.map((value, i): MapRow => ({
    ...rows[0], key: String(i), span: { start: i * 7, end: i * 7 + 6 },
    units: [i * 7, i * 7 + 6], value, target: i < 300 ? first : second,
    replacement: i < 300 ? "Mirot" : "Borel",
  }));
  render(<IdentityMap aliases={aliases} rows={synthetic} text={source} disabled={false} english={false}
    undo={false} redo={false} onUndo={noop} onRedo={noop} onLink={noop} onExclude={noop} onRestore={noop} onAdd={noop}
    onAddBatch={noop} onOriginal={noop} onAlias={noop} onFocusMention={noop} categoryLabels={categories} />);
  const map = within(screen.getByRole("region", { name: "Carte des identités" }));
  expect(map.getAllByRole("button", { name: /^MARTEL\s*Auto/ })).toHaveLength(2);
  expect(map.getByRole("button", { name: "MARTEL : 300 occurrences" })).toBeTruthy();
  expect(map.getByRole("button", { name: "MARTEL : 50 occurrences" })).toBeTruthy();
  expect(map.getByText(/350 substitutions actives/)).toBeTruthy();
});

it("finds a late page and alias among 350 mentions while preserving selection", () => {
  const values = Array.from({ length: 350 }, (_, index) => `Personne ${index}`);
  const source = values.join("\n");
  let start = 0;
  const synthetic = values.map((value, index): MapRow => {
    const from = start;
    start += value.length + 1;
    return {
      ...rows[0], key: String(index), span: { start: from, end: from + value.length },
      units: [from, from + value.length], value, page: index + 1,
      target: index < 175 ? first : second,
      replacement: index < 175 ? "Élise" : "Martin",
      ...(index === 349 ? { decision: true, status: "pending" as const, exportState: "pending" as const } : {}),
    };
  });
  render(<IdentityMap aliases={aliases} rows={synthetic} text={source} disabled={false} english={false}
    undo={false} redo={false} onUndo={noop} onRedo={noop} onLink={noop} onExclude={noop} onRestore={noop} onAdd={noop}
    onAddBatch={noop} onOriginal={noop} onAlias={noop} onFocusMention={noop} categoryLabels={categories} />);
  const map = within(screen.getByRole("region", { name: "Carte des identités" }));
  const search = map.getByLabelText("Rechercher une mention");
  fireEvent.change(search, { target: { value: "349" } });
  const late = map.getByRole("button", { name: /^Personne 348/ });
  fireEvent.click(late);
  expect(late.getAttribute("aria-pressed")).toBe("true");
  fireEvent.change(search, { target: { value: "Élise Mirot" } });
  expect(map.getByRole("button", { name: /^Personne 0/ })).toBeTruthy();
  fireEvent.change(search, { target: { value: "349" } });
  expect(map.getByRole("button", { name: /^Personne 348/ }).getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(map.getByRole("button", { name: "À décider (1)" }));
  expect(map.getByRole("button", { name: /^Personne 349/ })).toBeTruthy();
  expect(map.queryByRole("button", { name: /^Personne 348/ })).toBeNull();
});
