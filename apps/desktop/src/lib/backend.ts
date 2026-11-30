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
  model_loading: "Le moteur local est en cours de chargement.",
  model_missing: "Ressources du moteur manquantes. Extrayez le paquet Windows complet, puis réessayez.",
  model_invalid: "Ressources du moteur non conformes. Réessayez le téléchargement ou réextrayez le paquet Windows.",
  model_initialization: "Le moteur CPU n’a pas pu démarrer. Vérifiez le dossier assets et les prérequis Windows x64, puis relancez l’application.",
  model_download: "Impossible de télécharger le modèle GLiNER. Vérifiez votre connexion et la disponibilité du paquet, puis réessayez.",
  model_cache: "Impossible d’accéder au cache du modèle GLiNER. Vérifiez les droits d’accès et l’espace disque, puis réessayez.",
  inference_failed: "La détection locale a échoué. Aucun résultat exportable n’a été créé.",
  input_limit: "Un fragment du texte dépasse la capacité du moteur. Essayez avec un extrait plus court.",
  busy: "Une opération est déjà en cours. Attendez qu’elle se termine.",
  review_pending: "Terminez ou annulez la revue du fichier en cours.",
  review_expired: "Cette revue n’est plus disponible. Ouvrez de nouveau le fichier.",
  invalid_review: "Sélectionnez des passages complets, sans espace aux extrémités ni chevauchement.",
  no_substitutions: "Ajoutez ou conservez au moins une substitution pour exporter un fichier.",
  invalid_encoding: "Le fichier doit être un texte UTF-8 valide, avec ou sans BOM.",
  integrity: "La vérification du résultat a échoué. Aucun nouveau fichier n’a été validé.",
  read_failed: "Impossible de lire le fichier ou son dossier. Vérifiez son emplacement et vos droits d’accès.",
  file_too_large: "Le fichier dépasse la limite expérimentale de 1 Mio.",
  text_too_large: "La réponse dépasse la limite de 1 Mio.",
  local_path_required: "Choisissez un fichier sur un disque local, hors du réseau et des dossiers redirigés.",
  stale_selection: "Le dossier actif a changé. Reprenez l’action depuis le dossier sélectionné.",
  export_failed: "Impossible d’enregistrer le TXT. Vérifiez l’emplacement et les droits d’écriture.",
  destination_changed: "Le fichier de destination a changé. Relancez l’export pour vérifier la destination.",
  original_destination: "Le fichier original est protégé. Choisissez une autre destination.",
  not_exported: "Exportez d’abord le fichier TXT validé.",
  artifact_changed: "Le fichier exporté a été déplacé, remplacé ou modifié. Exportez de nouveau le résultat.",
};

export function messageFor(error: unknown, fallback: string, experimental = false): string {
  if (experimental) {
    if (error === "unsupported_file") return "Seuls les fichiers TXT sont pris en charge. Word, Excel et PowerPoint sont indisponibles.";
    if (error === "processing_failed") return "Impossible de traiter cette demande locale. Vérifiez la revue et réessayez.";
    if (error === "folder_unavailable") return "Impossible d’ouvrir le dossier d’export.";
  }
  return typeof error === "string" && Object.hasOwn(messages, error)
    ? messages[error as ServiceError]
    : fallback;
}

export async function connectBackend(): Promise<WorkspaceBackend> {
  if (isTauri()) {
    const info = await invoke<BackendInfo>("get_backend_info");
    if (info.mode === "native_experimental" && info.real_document_processing === true) {
      return {
        info,
        listSessions: () => invoke("list_sessions"),
        experimental: {
          modelStatus: () => invoke("get_model_status"),
          retryModel: () => invoke("retry_model"),
          pickReview: () => invoke("pick_txt_review"),
          review: (token) => invoke("get_txt_review", { token }),
          approve: (token, edits) => invoke("approve_txt_review", { token, edits }),
          cancel: (token) => invoke("cancel_txt_review", { token }),
          onDrop: (handler) => listen<NativeDropEvent<string>>("txt-file-dropped", ({ payload }) => handler(payload)),
          select: (sessionId) => invoke("select_txt_session", { sessionId }),
          exportFile: (sessionId, selection) => invoke("export_txt", { sessionId, selection }),
        },
        deanonymize: (sessionId, text, selection) => invoke("deanonymize_text", { sessionId, text, selection }),
        deleteSession: (sessionId) => invoke("delete_session", { sessionId }),
        reveal: (sessionId, selection) => invoke("reveal_in_folder", { sessionId, selection }),
        copyFile: (sessionId, selection) => invoke("copy_file_to_clipboard", { sessionId, selection }),
        copyText: (sessionId, text, selection) => invoke("copy_text_to_clipboard", { sessionId, text, selection }),
      };
    }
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
