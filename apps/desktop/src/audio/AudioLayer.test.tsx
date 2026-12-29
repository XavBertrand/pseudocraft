// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { demoAudio, idle } from "../../dev/audioDemo";
import AudioLayer from "./AudioLayer";
import { minutesLeft } from "./time";
import type { AudioStatus } from "./types";

afterEach(cleanup);

function start(initial: AudioStatus, language: "fr" | "en" = "fr") {
  let status = initial;
  const calls: string[] = [];
  render(<AudioLayer backend={demoAudio(() => status, calls)} every={5} initialLanguage={language} />);
  return { calls, become: (next: AudioStatus) => { status = next; } };
}

const ready: AudioStatus = { ...idle, here: { kind: "ready", id: 1 } };
const running = {
  here: true, caseName: "Aubrac", stage: "voices" as const,
  doneMs: 600_000, totalMs: 3_600_000, elapsedMs: 12_000, stageElapsedMs: 10_000,
};

describe("recording screens", () => {
  it("shows nothing while there is nothing", async () => {
    const { calls } = start(idle);
    await new Promise((done) => setTimeout(done, 30));
    expect(document.body.textContent).toBe("");
    expect(calls).toEqual([]);
  });

  it("proposes the known names before transcribing and sends what remains", async () => {
    const { calls } = start({ ...idle, here: { kind: "chosen" } });
    const field = await screen.findByLabelText("Noms attendus (facultatif)");
    expect((field as HTMLTextAreaElement).value).toBe("Aubrac\nDelorme");
    fireEvent.change(field, { target: { value: "Aubrac\n\n  Kervran  \n" } });
    fireEvent.click(screen.getByText("Transcrire"));
    await waitFor(() => expect(calls).toContain("start a Aubrac|Kervran"));
  });

  it("follows a transcription of another dossier without showing it, and can cancel it", async () => {
    const { calls } = start({ ...idle, running: { ...running, here: false } });
    await screen.findByText("Transcription en cours — dossier « Aubrac »");
    expect(screen.getByText(/Séparation des voix · Environ 3 min restantes/)).toBeTruthy();
    fireEvent.click(screen.getByText("Annuler la transcription"));
    await waitFor(() => expect(calls).toContain("cancel"));
    expect(calls.some((call) => call.startsWith("transcript"))).toBe(false);
  });

  it("applies a voice name everywhere, marks what was not written and keeps corrections", async () => {
    start(ready);
    const name = await screen.findByLabelText("Nom de l’intervenant 2");
    fireEvent.change(name, { target: { value: "Mme Aubrac" } });
    expect(screen.getAllByText("Mme Aubrac")).toHaveLength(2);
    expect(screen.getByText("[passage non transcrit]")).toBeTruthy();
    expect(screen.getByText("Intervenant inconnu")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Texte à 00:00:01"), { target: { value: "Corrigé." } });
    fireEvent.click(screen.getByText("Plus tard"));
    expect(screen.queryByText("Relire la transcription")).toBeNull();
    fireEvent.click(screen.getByText("Relire"));
    expect((screen.getByLabelText("Texte à 00:00:01") as HTMLTextAreaElement).value).toBe("Corrigé.");
    // The names review of a transcript does not exist yet.
    expect((screen.getByText("Continuer vers la revue des noms") as HTMLButtonElement).disabled).toBe(true);
  });

  it("asks before giving a transcript up", async () => {
    const { calls } = start(ready);
    fireEvent.click(await screen.findByText("Abandonner"));
    expect(calls.some((call) => call.startsWith("discard"))).toBe(false);
    const confirm = screen.getAllByText("Abandonner");
    fireEvent.click(confirm[confirm.length - 1]);
    await waitFor(() => expect(calls).toContain("discard a"));
  });

  it("removes a transcript as soon as another dossier is open", async () => {
    const { become } = start(ready);
    await screen.findByText("Relire la transcription");
    become({ ...idle, caseId: "b", readyElsewhere: ["Aubrac"] });
    await screen.findByText("Une transcription est prête dans le dossier « Aubrac ».");
    expect(screen.queryByText("Relire la transcription")).toBeNull();
    expect(document.body.textContent).not.toContain("Delorme");
  });

  it("says why a transcription failed, and speaks English", async () => {
    start({ ...idle, here: { kind: "refused", code: "engine", message: "La transcription a échoué." } }, "en");
    await screen.findByText("The transcription did not succeed");
    expect(screen.getByText("Close")).toBeTruthy();
  });
});

describe("time left", () => {
  it("waits for enough to be done, then counts the words still to write", () => {
    expect(minutesLeft({ ...running, stageElapsedMs: 1000 })).toBeNull();
    expect(minutesLeft({ ...running, doneMs: 1000 })).toBeNull();
    expect(minutesLeft(running)).toBe(3);
    expect(minutesLeft({ ...running, stage: "words", doneMs: 1_800_000, stageElapsedMs: 100_000 })).toBe(2);
    expect(minutesLeft({ ...running, stage: null })).toBeNull();
  });
});
