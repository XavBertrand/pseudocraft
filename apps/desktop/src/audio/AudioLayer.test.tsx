// @vitest-environment jsdom
import { EDIT_TRANSCRIPT, REVIEW_OPENED } from "./events";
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
  render(<AudioLayer backend={demoAudio(() => status, calls)} every={5} language={language} />);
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

  const absent: AudioStatus = { ...idle, here: { kind: "chosen", install: 849_000_000 } };

  it("asks to install before anything else when the models are absent", async () => {
    const { calls, become } = start(absent);
    await screen.findByText("Pour transcrire un enregistrement, il faut installer la transcription (849\u00a0Mo, une seule fois).",
      { normalizer: (text) => text });
    expect(screen.queryByText("Transcrire")).toBeNull();
    expect(calls).not.toContain("install");
    fireEvent.click(screen.getByText("Installer"));
    await waitFor(() => expect(calls).toContain("install"));
    // Done: the recording chosen goes on, without being chosen again.
    become({ ...idle, here: { kind: "chosen" } });
    await screen.findByLabelText("Noms attendus (facultatif)");
    expect(calls.filter((call) => call.startsWith("discard"))).toEqual([]);
  });

  it("announces what is left of an incomplete installation", async () => {
    start({ ...idle, here: { kind: "chosen", install: 120_000_000 } }, "en");
    await screen.findByText(/transcription has to be installed \(120\sMB, once\)/);
  });

  it("shows an installation already running, and can stop it", async () => {
    const { calls, become } = start({ ...absent, installing: { received: 300_000_000, total: 849_000_000 } });
    await screen.findByText("Installation de la transcription");
    expect(screen.queryByText("Installer")).toBeNull();
    fireEvent.click(screen.getByText("Annuler"));
    await waitFor(() => expect(calls).toContain("cancelInstall"));
    // Stopped: the question comes back, with what is left.
    become({ ...idle, here: { kind: "chosen", install: 549_000_000 } });
    await screen.findByText("Installer");
    expect(calls.filter((call) => call.startsWith("discard"))).toEqual([]);
  });

  it("gives the recording up when the installation is declined", async () => {
    const { calls } = start(absent);
    fireEvent.click(await screen.findByText("Annuler"));
    await waitFor(() => expect(calls).toContain("discard a"));
    expect(calls).not.toContain("install");
  });

  it("follows a transcription of another dossier without showing it, and can cancel it", async () => {
    const { calls } = start({ ...idle, running: { ...running, here: false } });
    await screen.findByText("Transcription en cours — dossier « Aubrac »");
    expect(screen.getByText(/Séparation des voix · Environ 3 min restantes/)).toBeTruthy();
    fireEvent.click(screen.getByText("Annuler la transcription"));
    await waitFor(() => expect(calls).toContain("cancel"));
    expect(calls.some((call) => call.startsWith("transcript"))).toBe(false);
  });

  it("opens as a text to read: no field, no list, no tool", async () => {
    start(ready);
    await screen.findByText("Relire la transcription");
    const dialog = document.querySelector("dialog")!;
    expect(dialog.querySelectorAll("input, textarea, select, fieldset")).toHaveLength(0);
    for (const tool of ["Couper au curseur", "Réunir au précédent", "Annuler la modification", "C’est la bonne voix"]) {
      expect(screen.queryByText(tool)).toBeNull();
    }
    expect(screen.getByText("Cliquez sur un paragraphe ou sur un nom pour corriger.")).toBeTruthy();
    expect(screen.getByText("[passage non transcrit]")).toBeTruthy();
    expect(screen.getByText("3 passages à vérifier")).toBeTruthy();
    // Two neighbouring turns of one voice are read on, under one name.
    expect(dialog.querySelectorAll(".audio-turn")).toHaveLength(4);
    expect(dialog.querySelectorAll(".audio-text")).toHaveLength(5);
    // Every paragraph can be heard without a mouse.
    expect(dialog.querySelectorAll(".audio-listen")).toHaveLength(5);
  });

  it("says which names it wrote, lets them be undone, and offers a correction everywhere", async () => {
    const line = (text: string, spellings: { start: number; end: number; name: string; certain: boolean }[] = []) =>
      ({ startMs: 0, endMs: 1000, voice: 1, text, uncertain: false, words: [], spellings });
    const transcript = { id: 1, durationMs: 2000, paragraphs: [
      line("Ici Vauselin.", [{ start: 4, end: 12, name: "Vauzelin", certain: true }]),
      line("Chez Kerven."), line("Merci Kerven."),
    ] };
    render(<AudioLayer backend={demoAudio(() => ready, [], transcript)} every={5} />);
    await screen.findByText("Noms corrigés d’après votre liste");
    expect(document.querySelector("u.audio-name")?.textContent).toBe("Vauzelin");
    fireEvent.click(screen.getByText("Annuler", { selector: ".audio-names button" }));
    expect(screen.queryByText("Noms corrigés d’après votre liste")).toBeNull();
    expect(screen.getByText("Ici Vauselin.")).toBeTruthy();
    fireEvent.click(screen.getByText("Chez Kerven."));
    const field = document.querySelector("textarea")!;
    fireEvent.change(field, { target: { value: "Chez Kervan." } });
    fireEvent.keyDown(field, { key: "Escape" });
    fireEvent.click(await screen.findByText("Corriger partout (1)"));
    expect(screen.getByText("Merci Kervan.")).toBeTruthy();
  });

  const reviewing: AudioStatus = { ...ready, reviewing: true };
  const ask = () => window.dispatchEvent(new CustomEvent(EDIT_TRANSCRIPT, { detail: { token: "r1", decisions: [] } }));

  it("opens the transcript again over its review, and leaves it unchanged without a new analysis", async () => {
    const { calls } = start(reviewing);
    await waitFor(() => expect(calls).toContain("transcript a"));
    expect(screen.queryByText("Relire la transcription")).toBeNull();
    ask();
    await screen.findByText("Revenir à la revue");
    expect(calls).toContain("edit a r1");
    expect(screen.queryByText("Abandonner")).toBeNull();
    fireEvent.click(screen.getByText("Continuer vers la revue des noms"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls.some((call) => call.startsWith("accept"))).toBe(false);
  });

  it("replaces the review by that of the corrected transcript", async () => {
    const { calls } = start(reviewing);
    await waitFor(() => expect(calls).toContain("transcript a"));
    ask();
    fireEvent.click(await screen.findByText(/Nous allons reprendre/));
    fireEvent.change(document.querySelector("textarea")!, { target: { value: "Autre chose." } });
    fireEvent.click(screen.getByText("Continuer vers la revue des noms"));
    await waitFor(() => expect(calls.find((call) => call.startsWith("accept"))).toContain("replacing r1"));
  });

  it("says why a reopened transcript cannot be heard, and still lets it be corrected", async () => {
    const calls: string[] = [];
    const backend = { ...demoAudio(() => reviewing, calls), edit: async () => ({ id: 1, recording: "missing" as const }) };
    render(<AudioLayer backend={backend} every={5} />);
    await waitFor(() => expect(calls).toContain("transcript a"));
    ask();
    await screen.findByText(/n’est plus à sa place/);
    expect(document.querySelector(".audio-mute")).toBeTruthy();
    expect(calls).not.toContain("prepare a");
  });

  it("hands what is accepted to the usual review, and waits behind it", async () => {
    const opened = vi.fn();
    window.addEventListener(REVIEW_OPENED, opened);
    const { calls, become } = start(ready);
    const button = await screen.findByText("Continuer vers la revue des noms");
    become({ ...ready, reviewing: true });
    fireEvent.click(button);
    await waitFor(() => expect(opened).toHaveBeenCalledTimes(1));
    expect(calls).toContain("accept a 1 5 ");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    window.removeEventListener(REVIEW_OPENED, opened);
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
  const texts = () => [...document.querySelectorAll<HTMLButtonElement>(".audio-text")];
  const field = () => document.querySelector<HTMLTextAreaElement>(".audio-editor textarea")!;
  const editors = () => document.querySelectorAll(".audio-editor");
  const opened = async () => {
    const all = start(ready);
    await screen.findByText("Relire la transcription");
    return all;
  };

  it("opens one paragraph at a time and keeps what was typed when it closes", async () => {
    await opened();
    fireEvent.click(texts()[0]);
    expect(editors()).toHaveLength(1);
    expect(document.activeElement).toBe(field());
    fireEvent.change(field(), { target: { value: "Corrigé." } });
    // Another paragraph: the first one closes, its correction stays.
    fireEvent.click(texts()[0]);
    expect(editors()).toHaveLength(1);
    expect(field().value).toContain("Bonjour Maître.");
    expect(texts()[0].textContent).toBe("Corrigé.");
    // Escape closes the paragraph only, and gives the keyboard back to it.
    fireEvent.keyDown(field(), { key: "Escape" });
    expect(editors()).toHaveLength(0);
    expect(screen.getByText("Relire la transcription")).toBeTruthy();
    expect(document.activeElement).toBe(texts()[1]);
    // So does a click elsewhere.
    fireEvent.click(texts()[1]);
    fireEvent.click(screen.getByText("Relire la transcription"));
    expect(editors()).toHaveLength(0);
    // Nothing is lost by closing the reading either.
    fireEvent.click(screen.getByText("Plus tard"));
    fireEvent.click(screen.getByText("Relire"));
    expect(texts()[0].textContent).toBe("Corrigé.");
  });

  it("offers undoing only once something was changed", async () => {
    await opened();
    expect(screen.queryByText("Annuler la modification")).toBeNull();
    fireEvent.click(texts()[0]);
    fireEvent.change(field(), { target: { value: "Autre." } });
    fireEvent.click(screen.getByText("Annuler la modification"));
    expect(texts()[0].textContent).toContain("Bonjour Madame Aubrac");
    expect(screen.queryByText("Annuler la modification")).toBeNull();
  });

  it("writes what was not transcribed", async () => {
    await opened();
    fireEvent.click(texts()[2]);
    expect(screen.getByText("[passage non transcrit]")).toBeTruthy();
    expect(screen.queryByText("Couper au curseur")).toBeNull();
    fireEvent.change(screen.getByLabelText("Ce qui est dit à 00:00:22 (facultatif)"), { target: { value: "Oui." } });
    fireEvent.keyDown(field(), { key: "Escape" });
    expect(texts()[2].textContent).toBe("Oui.");
    expect(screen.getByText("2 passages à vérifier")).toBeTruthy();
  });

  it("changes the voice, or says it is the right one", async () => {
    await opened();
    fireEvent.click(texts()[3]);
    fireEvent.click(screen.getByText("C’est la bonne voix"));
    expect(screen.queryByText("C’est la bonne voix")).toBeNull();
    expect(screen.getByText("2 passages à vérifier")).toBeTruthy();
    expect(field().value).toContain("Kervran");
    fireEvent.click(texts()[texts().length - 1]);
    const voice = screen.getByLabelText<HTMLSelectElement>("Voix à 00:00:42");
    fireEvent.change(voice, { target: { value: "new" } });
    expect(voice.selectedOptions[0].textContent).toBe("Intervenant 3");
  });

  it("cuts at the cursor and joins to the one before", async () => {
    await opened();
    fireEvent.click(texts()[0]);
    const whole = field().value;
    field().setSelectionRange(whole.indexOf("Nous"), whole.indexOf("Nous"));
    expect(screen.queryByText("Réunir au précédent")).toBeNull();
    fireEvent.click(screen.getByText("Couper au curseur"));
    expect(field().value).toBe("Bonjour Madame Aubrac, je suis Maître Delorme.");
    fireEvent.click(texts()[0]);
    expect(field().value).toBe("Nous allons reprendre le bail de l’atelier.");
    fireEvent.click(screen.getByText("Réunir au précédent"));
    // The joined paragraph stays open.
    expect(editors()).toHaveLength(1);
    expect(field().value).toBe(whole);
  });

  it("renames a voice everywhere from its name", async () => {
    await opened();
    fireEvent.click(screen.getAllByLabelText("Renommer Intervenant 2")[0]);
    const name = screen.getByLabelText("Nom de l’intervenant 2");
    fireEvent.change(name, { target: { value: "Mme Aubrac" } });
    fireEvent.keyDown(name, { key: "Enter" });
    expect(screen.queryByLabelText("Nom de l’intervenant 2")).toBeNull();
    expect(screen.getByText("Relire la transcription")).toBeTruthy();
    expect(screen.getAllByLabelText("Renommer Mme Aubrac")).toHaveLength(1);
    expect(document.activeElement).toBe(screen.getByLabelText("Renommer Mme Aubrac"));
  });

  it("goes from one passage to check to the next, and round again", async () => {
    await opened();
    const visited = () => texts().indexOf(document.activeElement as HTMLButtonElement);
    const seen = [];
    for (let i = 0; i < 4; i++) {
      fireEvent.click(screen.getByText("Suivant"));
      seen.push(visited());
    }
    expect(seen).toEqual([2, 3, 4, 2]);
    expect(editors()).toHaveLength(0);
  });
});

describe("the names screen", () => {
  it("is passed with Enter: the button has the keyboard once the names are there", async () => {
    start({ ...idle, here: { kind: "chosen" } });
    const transcribe = await screen.findByText("Transcrire");
    await waitFor(() => expect(document.activeElement).toBe(transcribe));
    expect(screen.getByText(/^Facultatif : Entrée suffit/)).toBeTruthy();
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
