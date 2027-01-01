// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { draft, name } from "../../review/fixtures";
import type { ReviewDraft } from "../../types/workspace";
import { NamesReview } from "./NamesReview";

afterEach(cleanup);
const noop = () => undefined;

// Invented names only.
const text = "Élise Zorvane est entendue.";

function show(over: Partial<ReviewDraft>, language: "fr" | "en" = "fr") {
  const review = { ...draft(text, { names: [name(text, "Zorvane")] }), format: "docx" as const, ...over };
  render(<NamesReview draft={review} approved={null} busy={false} exporting={false} exportCancelled={false}
    error={null} conflict={null} language={language} onClose={noop} onBack={noop} onExport={noop}
    onResolveIssue={noop} onApprove={vi.fn()} />);
  return () => screen.queryByRole("note")?.textContent ?? "";
}

it("says why a passage across two paragraphs cannot be hidden", async () => {
  const review = { ...draft(text, { names: [name(text, "Zorvane")] }), format: "docx" as const };
  render(<NamesReview draft={review} approved={null} busy={false} exporting={false} exportCancelled={false}
    error={null} conflict={null} language="fr" onClose={noop} onBack={noop} onExport={noop} onResolveIssue={noop}
    onApprove={vi.fn()} onDecideNames={vi.fn()}
    onPreviewPassage={vi.fn().mockRejectedValue("selection_across_passages")} />);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Cacher un passage" })); });
  fireEvent.change(screen.getByRole("textbox", { name: "Mots à cacher, tels qu’ils sont écrits" }),
    { target: { value: "est entendue" } });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Voir ce qui sera caché" })); });
  expect((await screen.findByRole("alert")).textContent).toContain("d’un paragraphe ou d’une case à l’autre");
});

it("says what a Word copy is, and what the reader left out, before the export", () => {
  const note = show({ wordWarnings: [{ kind: "image", occurrences: 2 }, { kind: "comment", occurrences: 1 }] });
  expect(note()).toContain("La copie sera un fichier Markdown");
  expect(note()).toContain("sans tableaux");
  expect(note()).toContain("2 images");
  expect(note()).toContain("1 commentaire");
});

it("shows no list of omissions when the reader left nothing out", () => {
  const note = show({}, "en");
  expect(note()).toContain("Markdown");
  expect(note()).not.toContain("Not copied");
});

it("counts a kind it does not know as unrecognized content", () => {
  const note = show({ wordWarnings: [{ kind: "something_new", occurrences: 3 }] });
  expect(note()).toContain("3 contenus non reconnus");
});

it("asks for the transcript again and lists what to look at, for a transcript alone", async () => {
  vi.stubEnv("VITE_AUDIO", "1");
  const asked: unknown[] = [];
  const listener = (event: Event) => asked.push((event as CustomEvent).detail);
  window.addEventListener("pseudocraft:edit-transcript", listener);
  show({ format: "audio", checkAgain: ["Vauzelin", "Brissac"] });
  expect(screen.getByText("À vérifier de nouveau").parentElement!.textContent).toContain("Vauzelin · Brissac");
  fireEvent.click(screen.getByRole("button", { name: "Modifier la transcription" }));
  expect(asked).toEqual([expect.objectContaining({ decisions: [] })]);
  window.removeEventListener("pseudocraft:edit-transcript", listener);
  cleanup();
  show({});
  expect(screen.queryByRole("button", { name: "Modifier la transcription" })).toBeNull();
  vi.unstubAllEnvs();
});
