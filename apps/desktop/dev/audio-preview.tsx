/** `?screen=setup|progress|elsewhere|ready|review|long|refused|names|again|reopened|voices&theme=clair|nuit&lang=fr|en` */
import { createRoot } from "react-dom/client";
import AudioLayer from "../src/audio/AudioLayer";
import { EDIT_TRANSCRIPT } from "../src/audio/events";
import { NamesReview } from "../src/components/names/NamesReview";
import { draft as reviewOf, name } from "../src/review/fixtures";
import type { AudioStatus } from "../src/audio/types";
import "../src/style.css";
import "../src/desk.css";
import { demoAudio, idle, longTranscript } from "./audioDemo";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "review";
const theme = query.get("theme");
if (theme) document.documentElement.dataset.theme = theme;
const running = {
  here: screen === "progress", caseName: "Bail de l’atelier", stage: "words" as const,
  doneMs: 1_260_000, totalMs: 3_600_000, elapsedMs: 120_000, stageElapsedMs: 80_000,
};
const states: Record<string, AudioStatus> = {
  setup: { ...idle, here: { kind: "chosen" } },
  progress: { ...idle, running },
  elsewhere: { ...idle, running, readyElsewhere: ["Succession fictive"] },
  ready: { ...idle, here: { kind: "ready", id: 1 } },
  review: { ...idle, here: { kind: "ready", id: 1 } },
  long: { ...idle, here: { kind: "ready", id: 2 } },
  refused: { ...idle, here: { kind: "refused", code: "audio_truncated",
    message: "Cet enregistrement est incomplet : la fin manque. Aucune transcription n'est produite." } },
};

states.reopened = { ...states.review, reviewing: true };
states.voices = { ...idle, here: { kind: "ready", id: 3 } };

// The names review of a transcript, as it stands behind the button.
const spoken = "[00:00:01] Intervenant 1 : Bonjour Madame Vauzelin, nous reprenons le bail.\n\n"
  + "[00:00:09] Intervenant 2 : Monsieur Brissac doit signer lundi.\n";
const review = { ...reviewOf(spoken, { names: [name(spoken, "Vauzelin"), name(spoken, "Brissac")] }),
  format: "audio" as const, filename: "entretien.m4a",
  checkAgain: screen === "again" ? ["Brissac"] : undefined };
const noop = () => undefined;
// One person heard as two voices, and a third who says one word.
const line = (voice: number, text: string, startMs: number) =>
  ({ startMs, endMs: startMs + 900, voice, text, uncertain: false, words: [] });
const long = "Nous allons reprendre le bail de l’atelier depuis le début, clause par clause.";
const three = { id: 3, durationMs: 9_000, names: { 2: "Mme Aubrac" },
  paragraphs: [line(1, long, 1_000), line(2, long, 2_000), line(3, "Oui.", 3_000), line(2, long, 4_000)] };
const backend = demoAudio(() => states[screen] ?? states.review, [], screen === "long" ? longTranscript(800) : screen === "voices" ? three : undefined);
if (screen === "reopened") {
  backend.edit = async () => ({ id: 1, recording: "missing" });
  if (query.get("do") === "applying") backend.accept = () => new Promise(() => {});
  if (query.get("do") === "failed") backend.accept = () => Promise.reject("failed");
  setTimeout(() => window.dispatchEvent(new CustomEvent(EDIT_TRANSCRIPT, { detail: { token: "r", decisions: [] } })), 600);
}

createRoot(document.getElementById("root")!).render(screen === "names" || screen === "again"
  ? <NamesReview draft={review} approved={null} busy={false} exporting={false} exportCancelled={false} error={null}
    conflict={null} language="fr" onClose={noop} onBack={noop} onExport={noop} onResolveIssue={noop} onApprove={noop} />
  : <>
  <main className="workspace" style={{ minHeight: "100vh" }}>
    <h1>Bail de l’atelier</h1>
    <p>Aperçu avec des données inventées.</p>
  </main>
  <AudioLayer backend={backend} every={1000} language={query.get("lang") === "en" ? "en" : "fr"} />
</>);

// `&open=3` opens the fourth paragraph, as a click would.
const opened = query.get("open");
if (opened !== null) {
  const click = () => {
    const text = document.querySelectorAll<HTMLButtonElement>(".audio-text")[Number(opened)];
    if (text) text.click();
    else setTimeout(click, 100);
  };
  setTimeout(click, 300);
}

// `?screen=reopened&do=…` goes on to one state of the reopened transcript.
const wanted = query.get("do");
if (screen === "reopened" && wanted) {
  const en = query.get("lang") === "en";
  const button = (label: string) => [...document.querySelectorAll("button")]
    .reverse().find((found) => found.textContent === label || found.getAttribute("aria-label") === label);
  const press = (french: string, english: string) => () => button(en ? english : french)?.click();
  const open = () => document.querySelector<HTMLButtonElement>(".audio-text")?.click();
  const type = () => {
    const field = document.querySelector("textarea");
    if (!field) return;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!
      .call(field, field.value.replace("Delorme", "Delorne"));
    field.dispatchEvent(new Event("input", { bubbles: true }));
  };
  const apply = press("Appliquer les modifications", "Apply the changes");
  const steps: Record<string, (() => void)[]> = {
    changed: [open, type, () => (document.activeElement as HTMLElement).blur()],
    applying: [open, type, apply],
    failed: [open, type, apply],
    drop: [open, type, press("Annuler les modifications", "Discard the changes")],
    leaving: [open, type, press("Fermer", "Close")],
  };
  (steps[wanted] ?? []).forEach((step, at) => setTimeout(step, 1200 + at * 400));
}

// `?screen=voices&do=named` opens the name of the third voice; `joined` picks the second.
if (screen === "voices" && query.get("do")) {
  setTimeout(() => [...document.querySelectorAll<HTMLButtonElement>(".audio-voice")][2]?.click(), 1200);
  if (query.get("do") === "joined") setTimeout(() => {
    const list = document.querySelector<HTMLSelectElement>(".audio-voice-edit select");
    if (!list) return;
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.set!.call(list, "2");
    list.dispatchEvent(new Event("change", { bubbles: true }));
  }, 1600);
}
