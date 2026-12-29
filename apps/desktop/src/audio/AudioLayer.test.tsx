// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { demoAudio, demoTranscript, idle } from "../../dev/audioDemo";
import AudioLayer from "./AudioLayer";
import { minutesLeft } from "./time";
import type { AudioBackend, AudioStatus } from "./types";

/** The sound output, ended by the test. */
let heard: { length: number; end: () => void }[] = [];
class Context {
  destination = {};
  createBuffer(_: number, length: number) { return { length, getChannelData: () => ({ set() {} }) }; }
  createBufferSource() {
    const source = {
      buffer: null as { length: number } | null, onended: null as (() => void) | null,
      connect() {}, stop() {},
      start() { heard.push({ length: source.buffer!.length, end: () => source.onended?.() }); },
    };
    return source;
  }
  close() { return Promise.resolve(); }
}
beforeEach(() => { heard = []; vi.stubGlobal("AudioContext", Context); });
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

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
    await waitFor(() => expect((field as HTMLTextAreaElement).value).toBe("Aubrac\nDelorme"));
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
    const chosen = () => screen.getAllByRole<HTMLSelectElement>("combobox", { name: /^Voix à/, hidden: true })
      .map((select) => select.selectedOptions[0].textContent);
    expect(chosen()).toEqual(["Intervenant 1", "Mme Aubrac", "Mme Aubrac", "Intervenant 1", "Intervenant inconnu"]);
    expect(screen.getByText("[passage non transcrit]")).toBeTruthy();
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

describe("correcting on screen", () => {
  it("writes what was not transcribed, changes a voice, cuts, joins and undoes", async () => {
    start(ready);
    const field = await screen.findByLabelText("Ce qui est dit à 00:00:22 (facultatif)");
    fireEvent.change(field, { target: { value: "Je crois que oui." } });
    expect(screen.queryByText("[passage non transcrit]")).toBeNull();
    fireEvent.change(field, { target: { value: "" } });
    expect(screen.getByText("[passage non transcrit]")).toBeTruthy();

    const voice = screen.getByRole<HTMLSelectElement>("combobox", { name: "Voix à 00:00:42", hidden: true });
    fireEvent.change(voice, { target: { value: "new" } });
    expect(voice.selectedOptions[0].textContent).toBe("Intervenant 3");
    expect(screen.getByLabelText("Nom de l’intervenant 3")).toBeTruthy();

    const first = screen.getByLabelText<HTMLTextAreaElement>("Texte à 00:00:01");
    const whole = first.value;
    first.setSelectionRange(whole.indexOf("Nous"), whole.indexOf("Nous"));
    fireEvent.click(screen.getByLabelText("Couper au curseur à 00:00:01"));
    expect(first.value).toBe("Bonjour Madame Aubrac, je suis Maître Delorme.");
    fireEvent.click(screen.getByLabelText(/^Réunir au précédent à 00:00:0[2-8]$/));
    expect(first.value).toBe(whole);
    for (let i = 0; i < 10; i++) fireEvent.click(screen.getByText("Annuler la modification"));
    expect(screen.queryByLabelText("Nom de l’intervenant 3")).toBeNull();
    expect((screen.getByText("Annuler la modification") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("listening", () => {
  const played = (calls: string[]) => calls.filter((call) => call.startsWith("play "));

  it("prepares the sound when the reading opens and drops it when it closes", async () => {
    const { calls } = start(ready);
    await screen.findByText("Relire la transcription");
    await waitFor(() => expect(calls).toContain("prepare a"));
    expect(calls).not.toContain("closeListening");
    fireEvent.click(screen.getByText("Plus tard"));
    await waitFor(() => expect(calls).toContain("closeListening"));
  });

  it("says it is preparing, then plays, and one paragraph at a time", async () => {
    const { calls } = start(ready);
    fireEvent.click(await screen.findByLabelText("Écouter à 00:00:01"));
    expect(screen.getByText("Préparation de l’écoute…")).toBeTruthy();
    await waitFor(() => expect(heard).toHaveLength(1));
    expect(screen.queryByText("Préparation de l’écoute…")).toBeNull();
    fireEvent.click(screen.getByLabelText("Écouter à 00:00:09"));
    await waitFor(() => expect(heard).toHaveLength(2));
    expect(screen.getAllByLabelText("Arrêter l’écoute")).toHaveLength(1);
    expect(played(calls)).toEqual(["play 1000 9000", "play 9800 21000"]);
    // Choosing another paragraph does not end a decoding it would need again.
    expect(calls).not.toContain("stopListening");
    fireEvent.click(screen.getByLabelText("Arrêter l’écoute"));
    await waitFor(() => expect(calls).toContain("stopListening"));
    expect(screen.queryByLabelText("Arrêter l’écoute")).toBeNull();
  });

  it("goes on past two minutes instead of stopping", async () => {
    const long = { ...demoTranscript, paragraphs: [{ ...demoTranscript.paragraphs[0], startMs: 0, endMs: 300_000 }] };
    const calls: string[] = [];
    render(<AudioLayer backend={demoAudio(() => ready, calls, long)} every={5} />);
    fireEvent.click(await screen.findByLabelText("Écouter à 00:00:00"));
    for (let part = 0; part < 3; part++) {
      await waitFor(() => expect(heard).toHaveLength(part + 1));
      heard[part].end();
    }
    await waitFor(() => expect(screen.queryByLabelText("Arrêter l’écoute")).toBeNull());
    expect(played(calls)).toEqual(["play 0 300000", "play 120000 300000", "play 240000 300000"]);
  });

  it("stops and forgets when another dossier is opened", async () => {
    const { calls, become } = start(ready);
    fireEvent.click(await screen.findByLabelText("Écouter à 00:00:01"));
    await waitFor(() => expect(heard).toHaveLength(1));
    become({ ...idle, caseId: "b" });
    await waitFor(() => expect(calls).toContain("closeListening"));
    expect(screen.queryByText("Relire la transcription")).toBeNull();
  });
});

describe("nothing fails silently", () => {
  const refused = "audio_status not allowed. Permissions associated with this command: allow-audio-status";
  const layer = (backend: Partial<AudioBackend>, status: AudioStatus = idle, every = 5) =>
    render(<AudioLayer backend={{ ...demoAudio(() => status), ...backend }} every={every} />);

  it("says so when the commands are refused, even before anything was answered", async () => {
    layer({ status: () => Promise.reject(refused) });
    expect((await screen.findByRole("alert")).textContent).toContain("Les enregistrements ne répondent pas.");
  });

  it("waits out a busy workspace, but not for ever", async () => {
    let calls = 0;
    layer({ status: () => ++calls < 4 ? Promise.reject("busy") : Promise.resolve(ready) });
    await screen.findByText("Relire la transcription");
    expect(screen.queryByRole("alert", { hidden: true })).toBeNull();
    cleanup();
    let asked = 0;
    layer({ status: () => { asked++; return Promise.reject("busy"); } });
    expect((await screen.findByRole("alert")).textContent).toContain("Une opération est déjà en cours");
    expect(asked).toBeGreaterThanOrEqual(10);
  });

  it("opens the names screen as soon as a recording is announced", async () => {
    let status: AudioStatus = idle;
    let announce = () => {};
    layer({
      status: () => Promise.resolve(status),
      onChange: (handler) => { announce = handler; return Promise.resolve(() => {}); },
      // The names of the dossier have not arrived yet.
      knownNames: () => new Promise(() => {}),
    }, idle, 1_000_000);
    await new Promise((done) => setTimeout(done, 20));
    status = { ...idle, here: { kind: "chosen" } };
    announce();
    await screen.findByLabelText("Noms attendus (facultatif)");
    expect(screen.getByText("Lecture des noms du dossier…")).toBeTruthy();
    expect((screen.getByText("Transcrire") as HTMLButtonElement).disabled).toBe(true);
  });

  it("says that the dossier's names could not be read and lets the user go on", async () => {
    layer({ knownNames: () => Promise.reject("storage_unavailable") }, { ...idle, here: { kind: "chosen" } });
    await waitFor(() => expect((screen.getByText("Transcrire") as HTMLButtonElement).disabled).toBe(false));
    expect(document.querySelector("dialog")!.textContent).toContain("Les noms du dossier n’ont pas pu être lus.");
  });

  it("shows why a command failed", async () => {
    layer({ cancel: () => Promise.reject("something broke") }, { ...idle, running });
    fireEvent.click(await screen.findByText("Annuler la transcription"));
    expect((await screen.findByRole("alert")).textContent).toBe("L’action n’a pas abouti.");
  });

  it("shows a transcript or a preparation which fails", async () => {
    layer({ transcript: () => Promise.reject("protected_data_unreadable") }, ready);
    await screen.findByRole("alert");
    cleanup();
    layer({ prepare: () => Promise.reject("playback_failed") }, ready);
    await waitFor(() => expect(document.querySelector("dialog")!.textContent)
      .toContain("Impossible d’écouter ce passage."));
  });
});

describe("what this build opens", () => {
  afterEach(() => vi.unstubAllEnvs());

  it("is named in refusals and on the drop zone, only with recordings", async () => {
    for (const audio of [false, true]) {
      vi.stubEnv("VITE_AUDIO", audio ? "1" : "");
      vi.resetModules();
      const { messageFor } = await import("../lib/backend");
      const { textes } = await import("../lib/textes");
      for (const error of ["unsupported_file", "unsupported_document"]) {
        expect(messageFor(error, "", true).includes("AAC")).toBe(audio);
        expect(messageFor(error, "", true, "en").includes("AAC")).toBe(audio);
      }
      expect(textes.fr.dropNote.includes("M4A, MP3, WAV et AAC")).toBe(audio);
      expect(textes.en.dropNote.includes("AAC")).toBe(audio);
    }
  });
});
