// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { GroupedIdentityReview } from "./GroupedIdentityReview";

afterEach(cleanup);

const spans = [1, 21, 41].map(start => ({ start, end: start + 10 }));
const group = { id: 2, kind: "person" as const, vetoes: [], members: spans.map(span => ({ span, vetoes: [] })) };
const context = (span: (typeof spans)[number]) => ({ before: "Contexte " + span.start, mention: "Jeanne Test", after: " du dossier." });

test("shows all contexts without individual actions; previews, confirms only the selected spans and supports undo", async () => {
  const prepare = vi.fn(async () => ({ alias: "Alias", rendered: "Alias proposé" }));
  const focus = vi.fn();
  const undo = vi.fn();
  render(<GroupedIdentityReview groups={[group]} disabled={false} canUse={() => true}
    context={context} focus={focus} prepare={prepare} undo={undo} english={false} />);
  fireEvent.click(screen.getByRole("button", { name: /Jeanne Test/ }));
  const card = screen.getByRole("article");
  expect(within(card).getAllByRole("blockquote")).toHaveLength(3);
  await within(card).findByText("Alias proposé");
  fireEvent.click(within(card).getAllByRole("button", { name: "Voir dans le texte" })[2]);
  expect(focus).toHaveBeenCalledWith(spans[2]);
  fireEvent.click(within(card).getAllByRole("checkbox")[2]);
  await within(card).findByText("Alias proposé");
  expect(prepare).toHaveBeenLastCalledWith(2, spans.slice(0, 2), false, undefined);
  fireEvent.click(within(card).getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
  await within(card).findByText(/Aucun export effectué/);
  expect(prepare).toHaveBeenLastCalledWith(2, spans.slice(0, 2), false, "Alias");
  fireEvent.click(screen.getByRole("button", { name: /Annuler la dernière/ }));
  expect(undo).toHaveBeenCalledOnce();
});

test("contradictions cannot be confirmed and stale proposals never look confirmed", async () => {
  const prepare = vi.fn(async () => { throw "review_expired"; });
  const clean = render(<GroupedIdentityReview groups={[group]} disabled={false} canUse={() => true}
    context={context} focus={() => {}} prepare={prepare} english={false} />);
  fireEvent.click(screen.getByRole("button", { name: /Jeanne Test/ }));
  await screen.findByRole("alert");
  expect(screen.queryByText(/Choix ajouté/)).toBeNull();
  clean.unmount();
  const focus = vi.fn();
  render(<GroupedIdentityReview groups={[{ ...group, vetoes: ["ExplicitCoordination"] }]} disabled={false}
    canUse={() => true} context={context} focus={focus} prepare={prepare} english={false} />);
  fireEvent.click(screen.getByRole("button", { name: /Jeanne Test/ }));
  expect(screen.getByText("Coordination explicite de mentions")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Voir le pseudonyme proposé" })).toBeNull();
  fireEvent.click(screen.getAllByRole("button", { name: "Voir dans le texte" })[1]);
  expect(focus).toHaveBeenCalledWith(spans[1]);
  expect(prepare).toHaveBeenCalledOnce();
});

test("short names start unchecked and only an explicit chosen subset can be confirmed", async () => {
  const prepare = vi.fn(async () => ({ alias: "Alias", rendered: "Alias proposé" }));
  render(<GroupedIdentityReview groups={[{...group, explicitSelection:true}]} disabled={false}
    canUse={() => true} context={context} focus={() => {}} prepare={prepare} english={false} />);
  fireEvent.click(screen.getByRole("button", { name: /Jeanne Test/ }));
  const items = screen.getAllByRole("checkbox") as HTMLInputElement[];
  expect(items.map(x => x.checked)).toEqual([false,false,false]);
  expect(prepare).not.toHaveBeenCalled();
  fireEvent.click(items[1]);
  expect(screen.queryByRole("button",{name:"Voir le pseudonyme proposé"})).toBeNull();
  fireEvent.click(items[2]);
  expect(prepare).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button",{name:"Voir le pseudonyme proposé"}));
  await screen.findByText("Alias proposé");
  fireEvent.click(screen.getByRole("button",{name:"Confirmer les occurrences sélectionnées"}));
  await screen.findByText(/Aucun export effectué/);
  expect(prepare).toHaveBeenLastCalledWith(2,spans.slice(1),false,"Alias");
  expect(items[0].checked).toBe(false);
});

test("titled surname proposals stay unchecked, with one explicit bulk selection and separate confirmation", async () => {
  const members = Array.from({length: 50}, (_, i) => ({span: {start: 20 * i + 1, end: 20 * i + 11}, vetoes: []}));
  const prepare = vi.fn(async () => ({ alias: "Alias", rendered: "Alias proposé" }));
  render(<GroupedIdentityReview groups={[{...group, members, explicitSelection:true, titledSurname:true}]} disabled={false}
    canUse={() => true} context={context} focus={() => {}} prepare={prepare} english={false} />);
  fireEvent.click(screen.getByRole("button", { name: /Jeanne Test/ }));
  const items = screen.getAllByRole("checkbox") as HTMLInputElement[];
  expect(items.filter(item => item.checked)).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "Sélectionner toutes les occurrences vérifiées" }));
  expect(items.filter(item => item.checked)).toHaveLength(50);
  expect(prepare).not.toHaveBeenCalled();
  fireEvent.click(items[49]);
  fireEvent.click(screen.getByRole("button", { name: "Voir le pseudonyme proposé" }));
  await screen.findByText("Alias proposé");
  fireEvent.click(screen.getByRole("button", { name: "Confirmer les occurrences sélectionnées" }));
  await screen.findByText(/Aucun export effectué/);
  expect(prepare).toHaveBeenLastCalledWith(2, members.slice(0,49).map(member => member.span), false, "Alias");
  expect(items[49].checked).toBe(false);
});
