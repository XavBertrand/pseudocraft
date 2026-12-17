// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { IdentityMap, type MapAlias, type MapRow } from "./IdentityMap";

afterEach(cleanup);
const noop = () => undefined;
const target = { kind: "existing", group: 3 } as const;

it("connects each exact replacement and differentiates pending, excluded and unavailable rows", () => {
  const aliases: MapAlias[] = [{ label: "Alias canonique", category: "person", target }];
  const values = ["Jean", "Monsieur Jean", "Jean", "test@example.invalid", "0000", "Abstrait", "Typologie"];
  const text = values.join("\n");
  let next = 0;
  const rows: MapRow[] = values.map((value, i) => {
    const start = next;
    const end = start + value.length;
    next = end + 1;
    return {
      key: String(i), span: { start, end }, units: [start, end], category: "person",
      value, status: "automatic", exportState: "active",
      ...([
        { target, replacement: "Célian" },
        { target, replacement: "Monsieur Célian" },
        { target, replacement: "Célian" },
        { category: "email", replacement: "contact@example.invalid" },
        { category: "iban", status: "pending", exportState: "pending", decision: true,
          replacement: "Chemin interdit", replacementReason: "Vérifier le compte" },
        { category: "passport", status: "excluded", exportState: "excluded", replacement: "Chemin interdit" },
        { exportState: "unavailable", target, replacementReason: "Le moteur ne renvoie pas cette valeur" },
      ] as const)[i],
    };
  });
  const choose = vi.fn();
  const link = vi.fn();
  render(<IdentityMap aliases={aliases} rows={rows} text={text} disabled={false} english={false}
    undo={false} redo={false} onUndo={noop} onRedo={noop} onLink={link} onExclude={noop} onRestore={noop}
    onAdd={noop} onAddBatch={noop} onOriginal={noop} onAlias={noop} onFocusMention={noop} onDecision={choose} />);
  const map = within(screen.getByRole("region", { name: "Carte des identités" }));
  const group = (name: RegExp) => map.getByRole("button", { name }).closest<HTMLElement>(".identity-map-group")!;
  expect(group(/^Jean\s*Auto/).dataset.exportState).toBe("active");
  expect(within(group(/^Jean\s*Auto/)).getByText("Alias canonique")).toBeTruthy();
  expect(map.getByRole("button", { name: /^Monsieur Jean/ }).title).toBe("Monsieur Jean → Monsieur Célian");
  expect(group(/^Monsieur Jean/)).toBe(group(/^Jean\s*Auto/));
  expect(group(/^Jean\s*Auto/).querySelectorAll(".identity-map-connector path")).toHaveLength(3);
  fireEvent.click(map.getByRole("button", { name: "Jean : 2 occurrences" }));
  expect(group(/^Monsieur Jean/).querySelectorAll(".identity-map-connector path")).toHaveLength(4);
  expect(map.getAllByRole("button", { name: /^Jean\s*Auto/ })).toHaveLength(2);
  expect(within(group(/^test@example/)).getByText("contact@example.invalid")).toBeTruthy();
  expect(group(/^test@example/).querySelector(".identity-map-connector path")).toBeTruthy();
  const waiting = group(/^0000/);
  expect(waiting.dataset.exportState).toBe("pending");
  expect(waiting.querySelector(".identity-map-connector path")).toBeTruthy();
  expect(within(waiting).getByText("Vérifier le compte")).toBeTruthy();
  fireEvent.click(within(waiting).getByRole("button", { name: /^0000/ }));
  expect(choose).toHaveBeenCalledWith(rows[4]);
  expect(group(/^Typologie/).dataset.exportState).toBe("unavailable");
  expect(group(/^Typologie/).querySelector(".identity-map-connector path")).toBeNull();
  expect(within(group(/^Typologie/)).getByText("Le moteur ne renvoie pas cette valeur")).toBeTruthy();
  expect(map.queryByText("Chemin interdit")).toBeNull();
  expect(map.getAllByText("Alias canonique")).toHaveLength(1);
  fireEvent.click(map.getByRole("button", { name: "À décider (1)" }));
  expect(map.getByRole("button", { name: /^0000/ })).toBeTruthy();
  expect(map.queryByRole("button", { name: /^Jean\s*Auto/ })).toBeNull();
  fireEvent.click(map.getByRole("button", { name: "Toutes les mentions" }));
  fireEvent.change(map.getByLabelText("Rechercher une mention"), { target: { value: "Alias canonique" } });
  expect(map.getAllByRole("button", { name: /^Jean\s*Auto/ })).toHaveLength(2);
  expect(map.queryByRole("button", { name: /^0000/ })).toBeNull();
  fireEvent.change(map.getByLabelText("Rechercher une mention"), { target: { value: "" } });
  fireEvent.change(map.getByLabelText("Filtrer"), { target: { value: "excluded" } });
  expect(group(/^Abstrait/).dataset.exportState).toBe("excluded");
  expect(group(/^Abstrait/).querySelector(".identity-map-connector path")).toBeNull();
  expect(within(group(/^Abstrait/)).getByText("Reste en clair")).toBeTruthy();
});
