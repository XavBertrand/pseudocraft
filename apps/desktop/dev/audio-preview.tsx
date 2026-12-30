/** `?screen=setup|progress|elsewhere|ready|review|long|refused&theme=clair|nuit&lang=fr|en` */
import { createRoot } from "react-dom/client";
import AudioLayer from "../src/audio/AudioLayer";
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

createRoot(document.getElementById("root")!).render(<>
  <main className="workspace" style={{ minHeight: "100vh" }}>
    <h1>Bail de l’atelier</h1>
    <p>Aperçu avec des données inventées.</p>
  </main>
  <AudioLayer backend={demoAudio(() => states[screen] ?? states.review, [], screen === "long" ? longTranscript(800) : undefined)} every={1000}
    initialLanguage={query.get("lang") === "en" ? "en" : "fr"} />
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
