import samples from "../../../../tests/fixtures/sessions.json";
import type { DeanonymizeResult, DeanonymizeSegment, FileKind, SessionSummary, WorkspaceBackend } from "../types/workspace";

interface MockSession {
  summary: SessionSummary;
  pseudonym_to_original: Record<string, string>;
}

const seed: MockSession[] = samples.map(({ summary, pseudonym_to_original }) => ({
  summary: { ...summary, file_kind: summary.file_kind as FileKind },
  pseudonym_to_original: Object.fromEntries(
    Object.entries(pseudonym_to_original).filter((entry): entry is [string, string] => typeof entry[1] === "string"),
  ),
}));
const word = /[\p{Alphabetic}\p{M}\p{Nd}\p{Pc}\u200c\u200d]/u;

function restore(input: string, dictionary: Record<string, string>): DeanonymizeResult {
  const keys = Object.keys(dictionary).sort((a, b) => b.length - a.length);
  const segments: DeanonymizeSegment[] = [];
  let cursor = 0;
  let start = 0;
  let previous = "";
  let restoredCount = 0;

  function literal(end: number) {
    if (end > start) {
      segments.push({ text: input.slice(start, end), is_restored: false, original_pseudonym: null });
    }
  }

  while (cursor < input.length) {
    const pseudonym = word.test(previous) ? undefined : keys.find((key) => {
      if (!input.startsWith(key, cursor)) return false;
      const next = input.codePointAt(cursor + key.length);
      return next === undefined || !word.test(String.fromCodePoint(next));
    });

    if (pseudonym) {
      literal(cursor);
      segments.push({ text: dictionary[pseudonym], is_restored: true, original_pseudonym: pseudonym });
      restoredCount++;
      cursor += pseudonym.length;
      start = cursor;
      previous = Array.from(pseudonym).at(-1) ?? "";
    } else {
      previous = String.fromCodePoint(input.codePointAt(cursor)!);
      cursor += previous.length;
    }
  }
  literal(cursor);

  return { plain_text: segments.map(({ text }) => text).join(""), segments, restored_count: restoredCount };
}

export function createBrowserBackend(delayMs = 600): WorkspaceBackend {
  const sessions = new Map(seed.map((session) => [session.summary.id, session]));
  let nextId = 1;
  function getSession(id: string): MockSession {
    const session = sessions.get(id);
    if (!session) throw "session_not_found";
    return session;
  }

  return {
    info: {
      mode: "browser_preview", local_only: true, real_document_processing: false,
      reveal_mock_file: false, copy_mock_file: false, copy_text: true,
    },
    async listSessions() {
      return Array.from(sessions.values(), ({ summary }) => ({ ...summary }));
    },
    async processFileName(filename) {
      if (/[\/\\\u0000]/u.test(filename)) throw "invalid_selection";
      const extension = filename.slice(filename.lastIndexOf(".") + 1).toLowerCase();
      if (filename.lastIndexOf(".") <= 0 || !["docx", "xlsx", "pptx", "txt"].includes(extension)) {
        throw "unsupported_file";
      }
      await new Promise((resolve) => setTimeout(resolve, delayMs));
      const kind = extension as FileKind;
      const template = seed.find((entry) => entry.summary.file_kind === kind) ?? seed[0];
      const index = nextId++;
      const summary: SessionSummary = {
        id: `demo-${index}`,
        original_filename: filename,
        anonymized_filename: `DEMONSTRATION-${index}.txt`,
        created_at: new Date().toISOString(),
        masked_count: template.summary.masked_count,
        file_kind: kind,
      };
      const previous = [...sessions];
      sessions.clear();
      sessions.set(summary.id, { ...template, summary });
      for (const [id, entry] of previous) sessions.set(id, entry);
      return { ...summary };
    },
    async deanonymize(id, text) {
      return restore(text, getSession(id).pseudonym_to_original);
    },
    async deleteSession(id) {
      getSession(id);
      sessions.delete(id);
    },
    async reveal(id) {
      getSession(id);
      throw "operation_unavailable";
    },
    async copyFile(id) {
      getSession(id);
      throw "operation_unavailable";
    },
    async copyText(id, input) {
      const result = restore(input, getSession(id).pseudonym_to_original);
      try {
        await navigator.clipboard.writeText(result.plain_text);
      } catch {
        throw "clipboard_failed";
      }
    },
  };
}
