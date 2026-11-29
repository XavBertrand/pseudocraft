import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { BackendInfo, NativeDropEvent, ServiceError, WorkspaceBackend } from "../types/workspace";

const messages: Record<ServiceError, string> = {
  unsupported_file: "Format non pris en charge. Choisissez un fichier DOCX, XLSX, PPTX ou TXT.",
  invalid_selection: "Sélectionnez un seul fichier valide.",
  session_not_found: "Ce dossier n’est plus disponible. Sélectionnez un autre dossier.",
  processing_failed: "La démonstration n’a pas pu traiter cette demande. Réessayez.",
  clipboard_failed: "Impossible de copier dans le presse-papiers. Réessayez.",
  folder_unavailable: "Impossible d’ouvrir le dossier de démonstration.",
  operation_unavailable: "Cette opération est indisponible dans ce mode.",
};

export function messageFor(error: unknown, fallback: string): string {
  return typeof error === "string" && Object.hasOwn(messages, error)
    ? messages[error as ServiceError]
    : fallback;
}

export async function connectBackend(): Promise<WorkspaceBackend> {
  if (isTauri()) {
    const info = await invoke<BackendInfo>("get_backend_info");
    if (info.mode !== "native_mock" || info.real_document_processing !== false) {
      throw "operation_unavailable";
    }
    return {
      info,
      listSessions: () => invoke("list_sessions"),
      pickFile: () => invoke("anonymize_file"),
      onNativeDrop: (handler) => listen<NativeDropEvent>("mock-file-dropped", ({ payload }) => handler(payload)),
      deanonymize: (sessionId, text) => invoke("deanonymize_text", { sessionId, text }),
      deleteSession: (sessionId) => invoke("delete_session", { sessionId }),
      reveal: (sessionId) => invoke("reveal_in_folder", { sessionId }),
      copyFile: (sessionId) => invoke("copy_file_to_clipboard", { sessionId }),
      copyText: (sessionId, text) => invoke("copy_text_to_clipboard", { sessionId, text }),
    };
  }

  if (import.meta.env.DEV) {
    const { createBrowserBackend } = await import("./browserMock");
    return createBrowserBackend();
  }

  throw "operation_unavailable";
}
