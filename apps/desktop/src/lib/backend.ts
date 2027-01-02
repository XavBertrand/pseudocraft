import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { nemoFailureMessage } from "./nemoDiagnostic";
import type { BackendConnection, BackendInfo, CaseDropEvent, ImportProgress, NativeDropEvent, ServiceError } from "../types/workspace";

/** What a build made with recordings opens, and how much of it. */
const withRecordings: Partial<Record<ServiceError, { fr: string; en: string }>> = {
  unsupported_file: {
    fr: "Format non pris en charge. Choisissez un fichier TXT, PDF, Word (.docx), ou un enregistrement M4A, MP3, WAV ou AAC.",
    en: "Unsupported format. Choose a TXT, PDF or Word (.docx) file, or an M4A, MP3, WAV or AAC recording.",
  },
  file_too_large: {
    fr: "Ce fichier est trop volumineux : 1 Mio au plus pour un TXT, 2 Gio pour un enregistrement.",
    en: "This file is too large: at most 1 MiB for a TXT, 2 GiB for a recording.",
  },
  transcription_running: {
    fr: "Une transcription est en cours. Attendez sa fin ou annulez-la.",
    en: "A transcription is running. Wait for it to end, or cancel it.",
  },
  transcription_waiting: {
    fr: "Ce dossier a déjà une transcription à relire. Relisez-la ou abandonnez-la avant d’en faire une autre.",
    en: "This case already has a transcript to read. Read it or give it up before making another one.",
  },
  playback_failed: {
    fr: "Impossible d’écouter ce passage. L’enregistrement a peut-être été déplacé ou modifié.",
    en: "This passage cannot be played. The recording may have been moved or changed.",
  },
};
withRecordings.transcript_needs_names = {
  fr: "La revue d’une transcription se fait par noms. Choisissez ce détecteur dans Options, puis recommencez.",
  en: "A transcript is reviewed by name. Choose that detector in Options, then try again.",
};
withRecordings.transcript_invalid = {
  fr: "Cette transcription ne peut pas être revue telle quelle : vide, trop longue, ou un nom de voix contient « : ».",
  en: "This transcript cannot be reviewed as it is: empty, too long, or a voice name contains “:”.",
};
withRecordings.unsupported_document = withRecordings.unsupported_file;

/** Said only by a build with recordings, from `withRecordings`. */
type RecordingError = "transcription_running" | "transcription_waiting" | "playback_failed"
  | "transcript_needs_names" | "transcript_invalid";

const messages: Record<Exclude<ServiceError, RecordingError>, string> = {
  unsupported_file: "Format non pris en charge. Choisissez un fichier DOCX, XLSX, PPTX ou TXT.",
  unsupported_document: "Format non pris en charge. Choisissez un fichier TXT UTF-8, un PDF ou un document Word (.docx).",
  word_not_docx: "Ce fichier n’est pas un document Word (.docx).",
  word_legacy: "L’ancien format .doc n’est pas pris en charge. Enregistrez le document au format .docx, puis ouvrez cette copie.",
  word_encrypted: "Ce document Word est chiffré ou protégé par mot de passe. Ouvrez une copie non protégée si vous y êtes autorisé.",
  word_macros: "Ce document Word contient des macros. Enregistrez-le au format .docx sans macros, puis ouvrez cette copie.",
  word_damaged: "Ce document Word est abîmé. Ouvrez-le dans Word, enregistrez une nouvelle copie, puis réessayez.",
  word_too_large: "Ce document Word dépasse les limites de traitement. Divisez-le en plusieurs fichiers.",
  word_unsupported: "Une partie de ce document Word ne peut pas être lue de façon vérifiable. Exportez-le en TXT UTF-8, puis ouvrez ce fichier.",
  word_needs_names: "Les documents Word s’ouvrent avec la revue par noms. Choisissez ce détecteur dans Options, puis rouvrez le document.",
  selection_across_passages: "La sélection passe d’un paragraphe ou d’une case à l’autre. Sélectionnez un passage à la fois.",
  word_reimport: "Ce document Word n’est plus lu comme lors de sa revue. Réimportez le document pour créer une nouvelle copie ; l’ancienne est intacte.",
  pdf_image_content: "Ce PDF contient une image ou une page sans texte vérifiable. Ouvrez un PDF entièrement textuel ou un TXT UTF-8.",
  pdf_encrypted: "Ce PDF est chiffré. Ouvrez une copie non chiffrée si vous y êtes autorisé.",
  pdf_unreliable_text: "Le texte de ce PDF ne peut pas être vérifié. Exportez le document source en TXT UTF-8, puis ouvrez ce fichier.",
  pdf_unsupported: "Ce PDF utilise une structure ou des éléments de page non pris en charge. Pour continuer, exportez le document source en TXT UTF-8.",
  pdf_invalid: "Ce fichier PDF ne peut pas être lu. Vérifiez son format ou exportez une nouvelle copie depuis le document source.",
  import_cancelled: "Import annulé. Le fichier et le dossier restent inchangés.",
  pdf_limit: "Ce PDF dépasse les limites de traitement. Divisez-le en fichiers plus petits ou exportez-le en TXT UTF-8.",
  ocr_assets_missing: "Le moteur d’exécution OCR manque au paquet. Réextrayez le ZIP complet.",
  ocr_model_missing: "Ce PDF nécessite la lecture OCR. Installez ou importez les modèles OCR dans Options → Modèles locaux, puis rouvrez le document.",
  ocr_model_download: "Le téléchargement des modèles OCR a échoué. Vérifiez la connexion, puis réessayez.",
  ocr_model_invalid: "Un modèle OCR n’a pas pu être vérifié. Réessayez le chargement.",
  ocr_model_cache: "Impossible de lire ou d’écrire le cache OCR dans votre dossier personnel. Vérifiez les droits d’accès et l’espace disque.",
  ocr_unresolved: "Une page ne peut pas être transcrite. Complétez son texte ou laissez-la de côté dans Détails et options.",
  ocr_preview_failed: "L’aperçu OCR a échoué. Vérifiez les ressources du moteur ou essayez un autre PDF.",
  invalid_selection: "Sélectionnez un seul fichier valide.",
  session_not_found: "Ce dossier n’est plus disponible. Sélectionnez un autre dossier.",
  processing_failed: "La démonstration n’a pas pu traiter cette demande. Réessayez.",
  clipboard_failed: "Impossible de copier dans le presse-papiers. Réessayez.",
  folder_unavailable: "Impossible d’ouvrir le dossier de démonstration.",
  operation_unavailable: "Cette opération est indisponible dans ce mode.",
  detector_unavailable: "Le détecteur enregistré n’existe pas dans cette version. Aucune analyse n’est lancée. Choisissez un détecteur dans Options.",
  nemo_analysis_incomplete: "L’analyse n’a pas pu être terminée. Aucun export n’est possible pour cette analyse. Réessayez ou choisissez explicitement le moteur M8 dans Options.",
  nemo_model_missing: "NeMo n’est pas prêt : GLiNER2 et le modèle de langue sélectionné doivent être installés et vérifiés. Consultez Options → Modèles locaux.",
  model_loading: "Le moteur local est en cours de chargement.",
  model_missing: "Modèle GLiNER ou moteur local manquant. Ouvrez Options → Modèles locaux pour installer GLiNER ou réextrayez le paquet complet.",
  model_invalid: "Ressources du moteur non conformes. Réessayez le téléchargement ou réextrayez le paquet Windows.",
  model_initialization: "Le moteur CPU n’a pas pu démarrer. Vérifiez le dossier assets et les prérequis Windows x64, puis relancez l’application.",
  model_install_busy: "Une installation est en cours ailleurs, peut-être dans une autre fenêtre de PseudoCraft. Attendez qu’elle se termine, puis réessayez.",
  model_install_cancelled: "Installation interrompue. Ce qui a été reçu est conservé : relancez pour reprendre.",
  model_disk_full: "Le disque est plein. Libérez de la place, puis relancez : le téléchargement reprendra.",
  model_pack_unpublished: "Cette version ne propose pas encore le téléchargement du modèle Base. Importez un dossier préparé : ses fichiers sont vérifiés.",
  model_download: "Impossible de télécharger le modèle. Vérifiez votre connexion et la disponibilité du paquet, puis réessayez.",
  model_cache: "Impossible d’accéder au cache du modèle. Vérifiez les droits d’accès et l’espace disque, puis réessayez.",
  inference_failed: "La détection locale a échoué. Aucun résultat exportable n’a été créé.",
  input_limit: "Un fragment du texte dépasse la capacité du moteur. Essayez avec un extrait plus court.",
  busy: "Une opération est déjà en cours. Attendez qu’elle se termine.",
  review_pending: "Terminez ou annulez la revue du fichier en cours.",
  historical_review_unavailable: "Cet export ne contient pas de revue enregistrée. Il reste restaurable s’il est disponible ; réimportez l’original pour modifier les correspondances.",
  historical_review_conflict: "Les associations historiques ne concordent plus avec le dossier actuel. Réimportez le document pour créer une nouvelle analyse ; l’ancien export est intact.",
  review_expired: "Cette revue n’est plus disponible. Ouvrez de nouveau le fichier.",
  identity_conflict: "Une substitution contredit une identité du dossier. Annulez puis rouvrez le fichier pour reprendre la revue.",
  unmasked_critical: "Un identifiant sensible resterait en clair. Vérifiez sa sélection avant d’exporter.",
  unmasked_sensitive: "Un passage sensible resterait en clair. Vérifiez la sélection avant d’exporter.",
  identifier_review_required: "Choisissez une action pour chaque passage signalé.",
  invalid_review: "La copie n’a pas pu être préparée.",
  review_values_changed: "Des remplacements ont changé. La carte a été actualisée ; vérifiez-la avant de relancer l’export.",
  no_substitutions: "Ajoutez ou conservez au moins une substitution pour exporter un fichier.",
  invalid_encoding: "Le fichier doit être un texte UTF-8 valide, avec ou sans BOM.",
  integrity: "La vérification du résultat a échoué. Aucun nouveau fichier n’a été validé.",
  replacement_unavailable: "Le moteur local ne peut pas produire un remplacement réversible pour une mention.",
  pseudonym_collision: "Le texte contient déjà un pseudonyme de ce dossier. Annulez la revue et vérifiez le texte source avant de le rouvrir.",
  read_failed: "Impossible de lire le fichier ou son dossier. Vérifiez son emplacement et vos droits d’accès.",
  file_too_large: "Le fichier dépasse la limite de 1 Mio.",
  text_too_large: "La réponse dépasse la limite de 1 Mio.",
  local_path_required: "Choisissez un fichier sur un disque local, hors du réseau et des dossiers redirigés.",
  stale_selection: "Le dossier actif a changé. Reprenez l’action depuis le dossier sélectionné.",
  export_failed: "Impossible d’enregistrer le fichier. Vérifiez l’emplacement et les droits d’écriture.",
  export_format_mismatch: "L’extension ne correspond pas au format choisi. Ouvrez à nouveau « Enregistrer sous » et utilisez la bonne extension.",
  destination_changed: "Le fichier de destination a changé. Relancez l’export pour vérifier la destination.",
  original_destination: "Le fichier original est protégé. Choisissez une autre destination.",
  not_exported: "Exportez d’abord le fichier TXT validé.",
  artifact_changed: "Le fichier exporté a été remplacé ou modifié. L’historique est conservé.",
  artifact_missing: "Le fichier exporté est manquant à sa destination. L’historique est conservé.",
  case_not_found: "Ce dossier n’est plus disponible. Actualisez la liste des dossiers.",
  revision_not_found: "Impossible de restaurer avec cet historique. Actualisez le dossier puis réessayez.",
  storage_unavailable: "Le stockage local des dossiers est indisponible. Vérifiez les droits d’accès et l’espace disque, puis réessayez.",
  update_unconfirmed: "La mise à jour n’a pas pu être confirmée, vos dossiers restent fermés. Vérifiez l’espace disque et les droits, puis relancez PseudoCraft.",
  storage_schema: "Cette version de PseudoCraft ne peut pas ouvrir la base de dossiers. Vérifiez la version installée.",
  protection_unavailable: "La protection des données du compte Windows (DPAPI) est indisponible. Ouvrez PseudoCraft sous votre compte Windows habituel.",
  protected_data_unreadable: "Des données protégées sont illisibles. Vérifiez que vous utilisez le compte Windows qui a créé le dossier.",
  invalid_name: "Saisissez un nom de dossier de 1 à 200 caractères.",
  stale_revision: "Le dictionnaire de ce dossier a changé. Analysez de nouveau le fichier et validez une nouvelle revue.",
  source_changed: "Le fichier source a changé. Analysez de nouveau le fichier.",
  destination_occupied: "Ce fichier existe déjà. Choisissez un autre nom ou un autre dossier de destination.",
  intervention_required: "Un export interrompu nécessite une intervention. Le fichier temporaire ou la destination n’a pas pu être vérifié.",
  recovery_required: "La publication n’a pas été confirmée. Vérifiez l’historique et lancez la vérification des exports interrompus.",
};

const pdfErrorsEn: Partial<Record<ServiceError, string>> = {
  ocr_unresolved: "A page could not be transcribed. Complete its text or exclude it in Details and options.",
  ocr_assets_missing: "The OCR runtime is missing. Extract the complete ZIP again.",
  detector_unavailable: "The saved detector does not exist in this version. No analysis was started. Choose a detector in Options.",
  nemo_analysis_incomplete: "The analysis could not be completed. This analysis cannot be exported. Retry or explicitly select M8 in Options.",
  nemo_model_missing: "NeMo is not ready: GLiNER2 and the selected language model must be installed and verified. See Options → Local models.",
  ocr_model_missing: "This PDF needs OCR. Install or import the OCR models in Options → Local models, then reopen the document.",
  ocr_model_download: "The OCR model download failed. Check your connection and try again.",
  model_install_busy: "An installation is already running, perhaps in another PseudoCraft window. Wait for it to finish, then try again.",
  model_install_cancelled: "Installation interrupted. What was received is kept: start again to resume.",
  model_disk_full: "The disk is full. Free some space and start again: the download will resume.",
  model_pack_unpublished: "This version does not offer the Base model for download yet. Import a prepared folder: its files are checked.",
  ocr_model_invalid: "An OCR model could not be verified. Retry loading the models.",
  ocr_model_cache: "The OCR cache in your home directory could not be accessed. Check permissions and disk space.",

  unsupported_document: "Unsupported format. Choose a UTF-8 TXT file, a PDF or a Word document (.docx).",
  word_not_docx: "This file is not a Word document (.docx).",
  word_legacy: "The old .doc format is not supported. Save the document as .docx, then open that copy.",
  word_encrypted: "This Word document is encrypted or password protected. Open an unprotected copy if you are authorized to do so.",
  word_macros: "This Word document contains macros. Save it as .docx without macros, then open that copy.",
  word_damaged: "This Word document is damaged. Open it in Word, save a new copy, then try again.",
  word_too_large: "This Word document exceeds the processing limits. Split it into several files.",
  word_unsupported: "Part of this Word document cannot be read in a verifiable way. Export it as UTF-8 TXT, then open that file.",
  word_needs_names: "Word documents open with the review by name. Choose that detector in Options, then reopen the document.",
  selection_across_passages: "The selection runs from one paragraph or cell into another. Select one passage at a time.",
  word_reimport: "This Word document no longer reads as when it was reviewed. Import it again to make a new copy; the earlier one is unchanged.",
  pdf_image_content: "This PDF contains an image or a page without verifiable text. Open a text-only PDF or a UTF-8 TXT file.",
  pdf_encrypted: "This PDF is encrypted. Open an unencrypted copy if you are authorized to do so.",
  pdf_unreliable_text: "The text in this PDF could not be verified. Export the source document as UTF-8 TXT, then open that file.",
  pdf_unsupported: "This PDF uses unsupported document structure or page elements. To continue, export the source document as UTF-8 TXT.",
  pdf_invalid: "This PDF could not be read. Check the file format or export a new copy from the source document.",
  import_cancelled: "Import cancelled. The original file and case were not changed.",
  pdf_limit: "This PDF exceeds the processing limits. Split it into smaller files or export it as UTF-8 TXT.",
};

/** The fixed code of a failed check, never anything else the error holds. */
function failedCheck(error: unknown): string | undefined {
  const code = typeof error === "object" && error !== null && "check_failed" in error
    ? (error as { check_failed: unknown }).check_failed : undefined;
  return typeof code === "string" && /^preview\.[a-z_]{1,30}$/.test(code) ? code : undefined;
}

export function messageFor(error: unknown, fallback: string, experimental = false, language: "fr" | "en" = "fr"): string {
  if (import.meta.env.VITE_AUDIO === "1" && typeof error === "string" && Object.hasOwn(withRecordings, error)) {
    return withRecordings[error as ServiceError]![language];
  }
  if (experimental) {
    const diagnostic = nemoFailureMessage(error, language);
    if (diagnostic) return diagnostic;
    const check = failedCheck(error);
    if (check) {
      const text = language === "en" ? pdfErrorsEn.integrity ?? messages.integrity : messages.integrity;
      return `${text} [integrity / ${check}]`;
    }
    if (language === "en" && typeof error === "string" && Object.hasOwn(pdfErrorsEn, error)) {
      return pdfErrorsEn[error as ServiceError]!;
    }
    if (error === "unsupported_file") return language === "en"
      ? "Choose a UTF-8 TXT file or a PDF."
      : "Choisissez un fichier TXT UTF-8 ou un PDF.";
    if (error === "processing_failed") return "Impossible de traiter cette demande locale. Vérifiez la revue et réessayez.";
    if (error === "export_failed") return "La vérification du fichier a échoué. Vérifiez les droits d’accès et choisissez un dossier sur un disque NTFS local pour exporter.";
    if (error === "folder_unavailable") return "Impossible d’ouvrir le dossier d’export.";
  }
  return typeof error === "string" && Object.hasOwn(messages, error)
    ? messages[error as Exclude<ServiceError, RecordingError>]
    : fallback;
}

export async function connectBackend(): Promise<BackendConnection> {
  if (isTauri()) {
    const info = await invoke<BackendInfo>("get_backend_info");
    if (info.mode === "native_experimental" && info.real_document_processing === true) {
      return {
        info,
        cases: {
          update: {
            status: () => invoke("get_update_status"),
            check: () => invoke("check_for_update"),
            download: () => invoke("start_update"),
            cancel: () => invoke("cancel_update"),
            setCheckAtStartup: (enabled) => invoke("set_update_check", { enabled }),
          },
          initialize: (recover) => invoke("initialize_cases", { recover }),
          create: (name) => invoke("create_case", { name }),
          open: (caseId) => invoke("open_case", { caseId }),
          rename: (selection, name) => invoke("rename_case", { selection, name }),
          delete: (caseId) => invoke("delete_case", { caseId }),
          history: (selection) => invoke("case_history", { selection }),
          setExportHistoryHidden: (selection, operationId, hidden) =>
            invoke("set_experimental_export_history_hidden", { selection, operationId, hidden }),
          reopenMappings: (selection, operationId) => invoke("reopen_case_mappings", { selection, operationId }),
          modelStatus: () => invoke("get_model_status"),
          setModelPreferences: (preferences) => invoke("set_model_preferences", { preferences }),
          downloadModels: (kind) => invoke("download_models", { kind }),
          importModelPack: (kind) => invoke("import_model_pack", { kind }),
          modelInstallation: () => invoke("get_model_installation"),
          installModels: () => invoke("install_models"),
          cancelModelInstallation: () => invoke("cancel_model_installation"),
          importModelsFolder: () => invoke("import_models_folder"),
          ocrPreviewPage: (selection, page, rotation, sessionId, resetRotation) => invoke("get_ocr_preview_page",
            { selection, page, rotation, sessionId, resetRotation }),
          closeOcrPreview: (selection, sessionId) => invoke("close_ocr_preview", { selection, sessionId }),
          approveOcrReview: (selection, sessionId, pages) => invoke("approve_ocr_review", { selection, sessionId, pages }),
          pickDocument: (selection) => invoke("pick_document", { selection }),
          cancelImport: (selection, importId) => invoke("cancel_document_import", { selection, importId }),
          onImportProgress: (handler) => listen<ImportProgress>("document-import-progress", ({ payload }) => handler(payload)),
          review: (selection, token) => invoke("get_txt_review", { selection, token }),
          assistance: {
            start: (selection, token, kind, budget) => invoke("start_txt_assistance", { selection, token, kind, budget }),
            poll: (selection, token, kind, jobId) => invoke("poll_txt_assistance", { selection, token, kind, jobId }),
            cancel: (selection, token, kind, jobId) => invoke("cancel_txt_assistance", { selection, token, kind, jobId }),
          },
          suggestGroupAlias: (selection, token, groupId, spans, detached, currentAliases, expectedAlias) =>
            invoke("suggest_group_alias", { selection, token, groupId, spans, detached, currentAliases, expectedAlias }),
          confirmCandidateGroup: (selection, token, groupId, spans, edits) =>
            invoke("confirm_candidate_group", { selection, token, groupId, spans, edits }),
          confirmDraftIdentityGroup: (selection, token, groupId, spans, edits) =>
            invoke("confirm_draft_identity_group", { selection, token, groupId, spans, edits }),
          suggestMappingAlias: (selection, token, span, category, currentAliases) =>
            invoke("suggest_mapping_alias", { selection, token, span, category, currentAliases }),
          decideNames: (selection, token, revision, nameDecisions, decisions) =>
            invoke("decide_txt_names", { selection, token, revision, nameDecisions, decisions }),
          previewHiddenPassage: (selection, token, revision, nameDecisions, start, end) =>
            invoke("preview_hidden_passage", { selection, token, revision, nameDecisions, start, end }),
          previewLeftValue: (selection, token, revision, nameDecisions, start, end) =>
            invoke("preview_left_value", { selection, token, revision, nameDecisions, start, end }),
          prepareReview: (selection, token, edits) => invoke("approve_txt_review", { selection, token, edits, prepareOnly: true }),
          approve: (selection, token, edits, expectedStamp) =>
            invoke("approve_txt_review", { selection, token, edits, expectedStamp }),
          resumeReview: (selection, token) => invoke("resume_txt_review", { selection, token }),
          cancel: (selection, token) => invoke("cancel_txt_review", { selection, token }),
          onDrop: (handler) => listen<CaseDropEvent>("document-file-dropped", ({ payload }) => handler(payload)),
          prepareMessage: (selection, text, answers) => invoke("prepare_message", { selection, text, answers }),
          copyMessage: (selection, token, edits, left, stamp, header) =>
            invoke("copy_message", { selection, token, edits, left, stamp, header }),
          setMessageUnsaved: (unsaved) => invoke("set_message_unsaved", { unsaved }),
          saveReviewDiagnostic: (selection, token, advanced, clientProjection) =>
            invoke("save_txt_review_diagnostic", { selection, token, advanced, clientProjection }),
          exportFile: (selection, token, filename) => invoke("export_txt", { selection, token, filename }),
          verify: (selection, operationId) => invoke("verify_case_export", { selection, operationId }),
          reveal: (selection, operationId) => invoke("reveal_in_folder", { selection, operationId }),
          copyFile: (selection, operationId) => invoke("copy_file_to_clipboard", { selection, operationId }),
          restore: (selection, text) => invoke("deanonymize_text", { selection, text }),
          copyText: (selection, text) => invoke("copy_text_to_clipboard", { selection, text }),
          pickWordRestore: (selection) => invoke("pick_word_restore", { selection }),
          setWordDrop: (selection, on) => invoke("set_word_drop", { selection, on }),
          openHeldWord: (selection, token, restore) => invoke("open_held_word", { selection, token, restore }),
          saveWordRestore: (selection, token, answers) => invoke("save_word_restore", { selection, token, answers }),
          revealWordRestore: (selection, token) => invoke("reveal_word_restore", { selection, token }),
        },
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
