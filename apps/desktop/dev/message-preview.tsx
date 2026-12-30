// "Écrire à l'IA" with a fake engine and invented names only.
// "?rien": nothing to hide. "?questions": every kind of question. "?erreur": a refusal.
// "?en": English. "?nuit": dark theme.
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import "../src/style.css";
import "../src/desk.css";
import type { BackendConnection, CaseView, MessageQuestion, NameAction, PreparedMessage } from "../src/types/workspace";

const query = new URLSearchParams(location.search);
if (query.has("nuit")) document.documentElement.style.colorScheme = "dark";
const item = { name: "Affaire Belrive (fictive)", id: "0", activeRevision: "fixture", lastUsedAt: Date.parse("2026-12-30T10:00:00") };
const view: CaseView = { selection: { caseId: "0", generation: 1 }, case: item, documents: [], mappingCount: 6 };

const known: [string, string, "person" | "place"][] = [["Claire", "Lise", "person"], ["Dupont", "Aury", "person"], ["Belrive", "Valmont", "place"]];
let message = "";
function prepared(text: string, actions: NameAction[]): PreparedMessage {
  message = text;
  const bytes = (to: number) => new TextEncoder().encode(text.slice(0, to)).length;
  const spans = (word: string) => [...text.matchAll(new RegExp(`\\b${word}\\b`, "gu"))]
    .map(found => ({ start: bytes(found.index), end: bytes(found.index + word.length) }));
  const found = known.filter(([word]) => spans(word).length);
  const rejected = (key: string) => actions.some(action => action.action === "not_a_name" && action.key === key);
  const accepted = actions.some(action => action.action === "is_name" && action.key === "zorvany");
  const names = found.filter(([, , kind]) => kind === "person").map(([original, pseudonym]) => ({
    key: original.toLowerCase(), original, pseudonym, role: "surname" as const, status: "auto" as const,
    occurrences: spans(original), parts: spans(original), attachedAutomatically: false }));
  if (accepted) names.push({ key: "zorvany", original: "Zorvany", pseudonym: "Meunier", role: "surname", status: "auto",
    occurrences: spans("Zorvany"), parts: spans("Zorvany"), attachedAutomatically: false });
  const asking = query.has("questions") && spans("Zorvany").length > 0;
  const questions: MessageQuestion[] = query.has("questions") && !text.includes("Dupont,")
    ? [{ id: "near:dupond", kind: "near", typed: "Dupond", known: "Dupont" },
      { id: "lower:julien", kind: "lower", typed: "julien" }] : [];
  return {
    questions, kept: query.has("questions") ? ["Morel"] : [], suspects: asking && !accepted && !rejected("zorvany") ? ["Zorvany"] : [],
    review: { selection: view.selection, revisionId: "fixture", token: `jeton-${++count}`, filename: "message.txt", format: "txt", text,
      entities: [], nameDecisions: actions,
      names: { revision: `demo-${actions.length}`, names, candidates: asking && !accepted
        ? [{ key: "zorvany", surface: "Zorvany", reason: "model_person_not_admitted", occurrences: spans("Zorvany") }] : [],
        replaced: found.filter(([, , kind]) => kind === "place").map(([original, replacement]) => (
          { kind: "place" as const, original, replacement, occurrences: spans(original), canKeep: true })),
        kept: [] } },
  };
}
let count = 0;
const connect = async (): Promise<BackendConnection> => ({
  info: { mode: "native_experimental", local_only: true, real_document_processing: true, reveal_mock_file: false, copy_mock_file: false, copy_text: true },
  cases: {
    initialize: async () => ({ cases: [item], issues: [] }), create: async () => view, open: async id => id === null ? null : view,
    rename: async () => item, delete: async () => {}, history: async () => view,
    modelStatus: async () => ({ state: "ready", ocr: { state: "ready" }, contextual: {
      s2_portable: true, namesDictionaryAvailable: true, detection_engine: "nemo", nemo_detector: "gliner25_c11_names",
      cache: { state: "ready" }, qwen3_cache: { state: "ready" } }, nemo: { state: "ready" } }) as never,
    downloadModels: async () => {}, importModelPack: async () => true, pickDocument: async () => null,
    cancelImport: async () => false, onImportProgress: async () => () => {}, review: async () => null,
    approve: async () => ({ token: "", filename: "", substitutions: 0, text: "" }), resumeReview: async () => {},
    cancel: async () => {}, onDrop: async () => () => {}, exportFile: async () => null, verify: async () => {},
    reveal: async () => {}, copyFile: async () => {}, copyText: async () => {},
    restore: async (_s, text) => ({ plain_text: text, segments: [{ text, is_restored: false }], restored_count: 0 }),
    prepareMessage: async (_s, text) => {
      if (query.has("erreur")) throw "processing_failed";
      return prepared(text, []);
    },
    copyMessage: async () => {},
    decideNames: async (_s, _t, _r, actions) => ({ review: prepared(message, actions).review, decisions: [], droppedDecisions: 0 }),
    previewLeftValue: async (_s, _t, _r, _a, start, end) => ({ left: [{ start, end }], hidden: [] }),
    prepareReview: async () => {
      const review = prepared(message, []).review;
      return { prepared: { stamp: "s".repeat(64), replacements: [
        ...review.names!.names.flatMap(name => name.occurrences.map(at => ({ ...at, category: "person" as const, replacement: name.pseudonym }))),
        ...review.names!.replaced!.flatMap(value => value.occurrences.map(at => ({ ...at, category: "location" as const, replacement: value.replacement })))] } };
    },
  },
});
createRoot(document.getElementById("root")!).render(<App connect={connect} />);
