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
  expect(within(firstGroup as HTMLElement).getByText("Lina Morgan", {selector: "strong"})).toBeTruthy();
  expect(within(firstGroup as HTMLElement).getByText("Élise", {selector: ".identity-alias-secondary"})).toBeTruthy();
  fireEvent.click(mention("Lina"));
  fireEvent.click(mention("Morgan"), { ctrlKey: true });
  fireEvent.click(map.getByRole("button", { name: "Regrouper" }));
  const search = map.getByRole("searchbox", { name: "Rechercher une identité" });
  const picker = within(search.closest(".identity-target-picker") as HTMLElement);
  expect(picker.queryByText("Lyon")).toBeNull();
  fireEvent.change(search, { target: { value: "Prisme" } });
  expect(picker.queryByText("Lina Morgan")).toBeNull();
  fireEvent.click(picker.getByRole("button", { name: /Maya Prisme.*Martin Borel/ }));
  expect(operations.onLink).toHaveBeenCalledExactlyOnceWith([rows[0], rows[2]], second);
});
it("groups existing selections explicitly, gates unrelated operations, and renames the real label", () => {
  const { operations, map, mention } = setup();
  const tools = () => within(map.getByRole("group", { name: "Actions sur les mentions sélectionnées" }));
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
  fireEvent.click(map.getByRole("button", { name: "Renommer l’identité réelle : Maya Prisme" }));
  fireEvent.change(map.getByRole("textbox", { name: "Nom réel de l’identité" }), { target: { value: "Maya Témoin" } });
  fireEvent.click(map.getByRole("button", { name: "Valider" }));
  expect(operations.onCanonical).toHaveBeenCalledExactlyOnceWith(aliases[1], "Maya Témoin");
  expect(mention("Lyon").getAttribute("draggable")).toBe("true");
  expect(mention("Octobre").getAttribute("draggable")).toBe("false");
});
