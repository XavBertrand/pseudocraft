import type { UpdateBackend } from "./update";
export type FileKind = "docx" | "xlsx" | "pptx" | "txt";
export type BackendMode = "browser_preview" | "native_mock" | "native_experimental";

export interface BackendInfo {
  mode: BackendMode;
  local_only: boolean;
  real_document_processing: boolean;
  reveal_mock_file: boolean;
  copy_mock_file: boolean;
  copy_text: boolean;
}

export interface SessionSummary {
  id: string;
  original_filename: string;
  anonymized_filename: string;
  created_at: string;
  masked_count: number;
  file_kind: FileKind;
}

export interface DeanonymizeSegment {
  text: string;
  is_restored: boolean;
  original_pseudonym: string | null;
  /** Native category of a restored value, when the dictionary knows it. */
  category?: string;
}

export interface DeanonymizeResult {
  plain_text: string;
  segments: DeanonymizeSegment[];
  restored_count: number;
}

export type ServiceError =
  | "unsupported_file" | "unsupported_document"
  | "word_not_docx" | "word_legacy" | "word_encrypted" | "word_macros" | "word_damaged"
  | "word_too_large" | "word_unsupported" | "word_needs_names" | "selection_across_passages" | "word_reimport"
  | "pdf_image_content" | "pdf_encrypted" | "pdf_unreliable_text" | "pdf_unsupported" | "pdf_invalid" | "pdf_limit"
  | "import_cancelled"
  | "transcription_running" | "playback_failed" | "transcription_waiting" | "transcript_needs_names" | "transcript_invalid"
  | "ocr_assets_missing" | "ocr_preview_failed" | "ocr_unresolved"
  | "ocr_model_missing"
  | "ocr_model_download" | "ocr_model_invalid" | "ocr_model_cache"
  | "invalid_selection"
  | "session_not_found"
  | "processing_failed"
  | "clipboard_failed"
  | "folder_unavailable"
  | "operation_unavailable"
  | "model_loading" | "model_missing" | "model_invalid" | "model_initialization"
  | "model_download" | "model_cache"
  | "model_install_busy" | "model_install_cancelled" | "model_disk_full" | "model_pack_unpublished"
  | "nemo_analysis_incomplete" | "nemo_model_missing" | "detector_unavailable"
  | "inference_failed" | "input_limit" | "busy" | "review_pending" | "review_expired" | "historical_review_conflict" | "historical_review_unavailable"
  | "invalid_review" | "identifier_review_required" | "unmasked_sensitive" | "unmasked_critical" | "identity_conflict" | "no_substitutions" | "invalid_encoding" | "integrity" | "read_failed"
  | "pseudonym_collision" | "replacement_unavailable" | "review_values_changed"
  | "file_too_large" | "text_too_large" | "local_path_required" | "stale_selection"
  | "case_not_found" | "revision_not_found" | "storage_unavailable" | "storage_schema"
  | "protection_unavailable" | "protected_data_unreadable" | "invalid_name" | "stale_revision" | "source_changed" | "destination_occupied" | "intervention_required" | "recovery_required"
  | "update_unconfirmed"
  | "export_failed" | "export_format_mismatch" | "destination_changed" | "original_destination" | "not_exported" | "artifact_changed" | "artifact_missing";

export type NativeDropEvent<T = SessionSummary> =
  | { status: "started" }
  | { status: "finished"; result: { Ok: T } | { Err: ServiceError } };

type ModelState =
  | { state: "idle" | "loading" | "ready" }
  | { state: "downloading"; received: number; total: number }
  | { state: "failed"; error: ServiceError };

export type ModelKind = "gliner" | "ocr" | "orientation" | "slanet" | "contextual" | "gliner2" | "qwen3";
export type DetectionEngine = "m8" | "nemo";
export type NemoProfile = "reference" | "legal_fr" | "experimental_s2";
export type NemoLlm = "qwen_2_5_1_5b" | "qwen_3_4b_instruct_2507";
export type NemoPromptProfile = "reference" | "qwen_compact";
export interface ModelPreferences {
  contextual_enabled: boolean;
  augmentation_enabled?: boolean;
  automatic_downloads: boolean;
  provision_orientation?: boolean;
  provision_tables?: boolean;
  inference_device?: "auto" | "cpu" | "cuda";
  detection_engine?: DetectionEngine;
  nemo_profile?: NemoProfile;
  nemo_detector?: "n0" | "c11" | "gliner25_c11_names" | "unavailable";
  nemo_llm?: NemoLlm;
  nemo_llm_enabled?: boolean;
  nemo_prompt_profile?: NemoPromptProfile;
}
type AcceleratorProbe = { state: "checking" | "forced_cpu" | "available" | "unavailable" };
export type InferenceDeviceStatus = {
  requested: "auto" | "cpu" | "cuda";
  used: "cpu" | "cuda" | "metal" | "core_ml" | null;
  fallback: string | null;
};
export type InstallStep = "detection" | "reading" | "orientation" | "tables" | "transcription";
/** Bytes of the one-click installation: all of them, those on disk, the space left. */
export type ModelInstallation = {
  repository: string | null; revision: string | null; total: number; free: number | null;
  steps: { step: InstallStep; bytes: number; received: number; interrupted: boolean }[];
  /** Bytes of what earlier versions downloaded, which stays on disk. */
  old: number;
};
export type ModelStatus = ModelState & { installation?: { step?: InstallStep; received: number; total: number }; cuda_compiled?: boolean; accelerator_probe?: AcceleratorProbe; inference_devices?: InferenceDeviceStatus[]; nemo_inference_device?: InferenceDeviceStatus; ocr: ModelState; orientation?: ModelState; slanet?: ModelState; nemo?: ModelState; transcription?: ModelState; contextual?: ModelPreferences & { cache: ModelState; qwen3_cache?: ModelState; runtime_available?: boolean; s2_portable?: boolean; namesDictionaryAvailable?: boolean; detectorUnavailable?: boolean } };

export const categories = {
  sensitive_data: "Donnée sensible",
  person: "Personne", organization: "Organisation", location: "Lieu", address: "Adresse postale",
  email: "Courriel", phone_number: "Téléphone", date: "Date", iban: "IBAN", nir: "Numéro de sécurité sociale",
  siren: "SIREN", siret: "SIRET", username: "Identifiant de connexion", case_id: "Référence de dossier",
  credit_card: "Carte bancaire", bank_account: "Compte bancaire", license_plate: "Immatriculation",
  passport: "Passeport", url: "Lien Internet", employee_id: "Identifiant RH", student_id: "Identifiant élève", driving_licence: "Permis de conduire", identity_card: "Carte d’identité",
} as const;

export interface ManualSpan {
  start: number;
  end: number;
  category: keyof typeof categories;
}

export interface IdentityCandidate {
  id: number;
  original: string;
  pseudonym: string;
  saved: boolean;
  compatible: boolean;
  individualOnly?: boolean;
}

export interface PendingOccurrence extends ManualSpan {
  reason: "identifier" | "ambiguous_identity" | "identity_conflict";
  candidates: IdentityCandidate[];
  canMaskAmbiguousPerson?: boolean;
  canExcludeAsFalsePositive?: boolean;
  canReclassifyIdentity?: boolean;
  /** Native rule: false when the export refuses to leave this passage in clear. */
  canKeepInClear?: boolean;
}

export type ReviewDecision =
  | { action: "substitute" | "keep" | "separate" | "mask_ambiguous_person" | "exclude_false_positive" }
  | { action: "link"; candidate: number }
  | { action: "reclassify_identity"; category: "person" | "organization" | "location" };

export interface AugmentationAdvice {
  suggestions: { span: { start: number; end: number }; category: "person" | "organization" | "location" }[];
  windowLimitReached: boolean;
  unavailable: boolean;
  withheldConflicts: number;
}

export type AssistanceKind = "augmentation" | "validator";
export interface AugmentationProgress {
  totalWindows: number;
  examinedWindows: number;
  failedWindows: number;
  unexaminedWindows: number;
  coveredBytes: number;
  sourceBytes: number;
  cancelled: boolean;
}
export interface ContextualProgress {
  eligible: number;
  examined: number;
  abstentions: number;
  invalid: number;
  unexamined: number;
  cancelled: boolean;
}
export interface AssistanceUpdate {
  status: "running" | "complete" | "cancelled" | "failed";
  waitingForModel?: boolean;
  progress?: AugmentationProgress | ContextualProgress;
  augmentation?: AugmentationAdvice;
  suggestions?: ReviewAdvisory[];
}
export interface ReviewAssistance {
  start(selection: CaseSelection, token: string, kind: AssistanceKind, budget?: number): Promise<number>;
  poll(selection: CaseSelection, token: string, kind: AssistanceKind, jobId: number): Promise<AssistanceUpdate>;
  cancel(selection: CaseSelection, token: string, kind: AssistanceKind, jobId: number): Promise<void>;
}
// Advisory React snapshot only. Numeric positions are versioned in the
// native diagnostic serializer; there are no document spans or free strings.
export interface FrontendGroupWorkload {
  pendingDistinct: number;
  pendingInUsableGroup: number;
  pendingProposedButUnavailable: number;
  pendingNeverProposed: number;
  collectiveGroups: number;
  selectionGroups: number;
  overlappingGroups: number;
}
export interface FrontendGroupProjection {
  reviewEditingView: boolean;
  workload?: FrontendGroupWorkload;
  proposedGroups: number;
  proposedDistinct: number;
  actionableGroups: number;
  coveredDistinct: number;
  notCoveredDistinct: number;
  exclusive: number[];
  globalReasons: number[];
  memberReasons: number[];
  uiReasons: number[];
}
export interface GroupedReview {
  id: number;
  kind: "person" | "organization";
  explicitSelection?: boolean;
  titledSurname?: boolean;
  draftTarget?: MappingTarget;
  draftTargetLabel?: string;
  vetoes: string[];
  members: { span: Pick<ManualSpan, "start" | "end">; vetoes: string[]; candidate?: number }[];
}

export type NameAction =
  | { action: "is_name" | "not_a_name" | "detach"; key: string }
  | { action: "add_name"; start: number; end: number }
  | { action: "attach"; variant: string; base: string }
  | { action: "keep_value" | "replace_kept" | "declare_place" | "declare_organization"; start: number; end: number }
  | { action: "recategorize"; start: number; end: number; category: WordKind }
  | { action: "hide_passage" | "leave_sensitive"; start: number; end: number }
  | { action: "hide_as"; start: number; end: number; category: WordKind };

/** What the user may say a word is. */
export type WordKind = "person" | "place" | "organization" | "address" | "date" | "phone" | "email" | "reference"
  | "official_number" | "other";

export interface NameEntry {
  key: string;
  original: string;
  pseudonym: string;
  role: "given" | "surname" | "ambivalent";
  status: "auto" | "ask";
  /** Where the name is written: UTF-8 byte ranges of the document body. */
  occurrences: { start: number; end: number }[];
  /** Where this word itself is written, inside `occurrences`. */
  parts: { start: number; end: number }[];
  attachedTo?: string;
  attachedAutomatically: boolean;
  /** Added by the user: only undo applies. */
  added?: boolean;
  /** What else the native side accepts this name to be. */
  corrections?: WordKind[];
}

export interface NameCandidate {
  key: string;
  surface: string;
  reason: "capitalized_unknown" | "model_person_not_admitted" | "near_variant";
  near?: string;
  occurrences: { start: number; end: number }[];
  /** A common word which is not a listed given name (informational). */
  commonWord?: boolean;
  /** Native rule: false when "it is a name" and "attach" cannot apply to this key. */
  attach?: boolean;
  /** The occurrence "add as a name" accepts when the key itself cannot be decided. */
  add?: { start: number; end: number };
}

/** An information other than a name which the export replaces. */
export interface ReplacedValue {
  kind: "birth_date" | "date" | "case_number" | "postal_code" | "street" | "place"
    | "department" | "department_code" | "organization" | "cedex" | "address_line" | "masked"
    | "person" | "address";
  original: string;
  replacement: string;
  occurrences: { start: number; end: number }[];
  canKeep: boolean;
  /** What else the native side accepts this value to be. */
  corrections?: WordKind[];
}

/** A value left in clear without a question, with its reason. */
export interface KeptValue {
  original: string;
  reason: "model_birth_label" | "not_a_birth_date" | "temporal" | "ordinary_words"
    | "public_number" | "geography" | "user_kept";
  occurrences: { start: number; end: number }[];
  canReplace: boolean;
  /** What the value is, for one the user chose to keep. */
  kind?: ReplacedValue["kind"];
}

/** A name the user rejected, listed elsewhere or not. */
export interface RejectedName {
  key: string;
  original: string;
  /** Where the word is written and nothing else of the review covers it. */
  occurrences: { start: number; end: number }[];
}

export interface NameMap {
  names: NameEntry[];
  candidates: NameCandidate[];
  replaced?: ReplacedValue[];
  kept?: KeptValue[];
  rejected?: RejectedName[];
  /** Indices of standard questions about one same value: one answer each. */
  questionGroups?: number[][];
  /** The names typed for voices which are asked, or said to be a person: each
   * is a person's, and hiding it leaves what `stays` says, by construction. */
  voices?: { start: number; end: number; stays: { start: number; end: number }[] }[];
  /** The category the user chose, where the review did not offer it. */
  chosen?: { span: { start: number; end: number }; category: WordKind }[];
  /** What the model took a word for where the review names no category. */
  suggested?: { span: { start: number; end: number }; category: WordKind }[];
  /** Sensitive values the user confirmed as visible; `by`: the start of every
   * confirmation which shows it, one covering every writing of a value. */
  confirmed?: { start: number; end: number; by: number[] }[];
  revision: string;
}

/** Everything a confirmation shows before a sensitive value is left in clear. */
export interface LeftValue {
  /** Every writing of the value which would be left. */
  left: { start: number; end: number }[];
  /** What stays replaced inside them: a name keeps its own decision. */
  hidden: { start: number; end: number }[];
}

/** Response of `decide_txt_names`: both views are recomputed together. */
export interface NameDecisionResult {
  review: ReviewDraft;
  decisions: (ReviewDecision | { action: "automatic" })[];
  droppedDecisions: number;
}

export interface ReviewDraft {
  analysisRoute?: "n0_standard" | "c11_standard" | "c11_names";
  names?: NameMap;
  nameDecisions?: NameAction[];
  groupedReview?: GroupedReview[];
  detectionEngine?: DetectionEngine;
  nemoProfile?: NemoProfile;
  nemoLlmEnabled?: boolean;
  nemoMapping?: {
    nativeEntities: number;
    preservedByProfile: number;
    coveredByIndependentRule: number;
    partialIndependentConflicts?: number;
    neutralFragmentsToReview?: number;
  };
  augmentation?: AugmentationAdvice;
  token: string;
  filename: string;
  format?: "txt" | "pdf" | "docx" | "audio";
  /** A transcript corrected without its recording. */
  recordingLost?: "missing" | "changed";
  /** Words whose choice did not follow a corrected transcript. */
  checkAgain?: string[];
  /** What the Word reader left out: kinds and counts, never text. */
  wordWarnings?: { kind: string; occurrences: number }[];
  ocrReviewed?: boolean;
  pageStarts?: number[];
  wrappedTablePages?: number[];
  text: string;
  entities: (ManualSpan & { index: number; mayExclude?: boolean; source: "model" | "rule" | "propagation" | "manual" | "nemo"; group?: number; pseudonym?: string | null; canonicalPseudonym?: string })[];
  identifierReviews?: PendingOccurrence[];
  historicalEdits?: {
    excluded: number[];
    added: ReviewEdits["added"];
    separated: number[];
    decisions: (ReviewDecision | null)[];
    mapping: MappingEdit[];
    iterationProofs?: MappingEdit[];
    reclassified?: ManualSpan[];
    merged?: MergedReviewMention[];
    canonical_labels?: CanonicalLabel[];
  };
}

export type MappingTarget =
  | { kind: "existing"; group: number }
  | { kind: "new"; anchor: Pick<ManualSpan, "start" | "end"> }
  | { kind: "replacement"; anchor: Pick<ManualSpan, "start" | "end">; generation: number; alias?: string };

export interface SuggestedReviewAlias { alias: string; rendered: string }

export interface MappingEdit {
  span: Pick<ManualSpan, "start" | "end">;
  target: MappingTarget;
}

export interface CanonicalLabel {
  target: MappingTarget;
  label: string;
}

export interface MergedReviewMention extends ManualSpan {
  fragments: Pick<ManualSpan, "start" | "end">[];
}

export interface ReviewEdits {
  nameDecisions?: NameAction[];
  excluded: number[];
  added: (ManualSpan & { separate?: boolean })[];
  separated?: number[];
  mapping?: MappingEdit[];
  iterationProofs?: MappingEdit[];
  reclassified?: ManualSpan[];
  merged?: MergedReviewMention[];
  canonical_labels?: CanonicalLabel[];
  unassigned?: Pick<ManualSpan, "start" | "end">[];
  decisions?: (ReviewDecision | { action: "automatic" })[];
}

export interface WorkspaceBackend {
  info: BackendInfo;
  listSessions(): Promise<SessionSummary[]>;
  pickFile?(): Promise<SessionSummary | null>;
  processFileName?(filename: string): Promise<SessionSummary>;
  onNativeDrop?(handler: (result: NativeDropEvent) => void): Promise<() => void>;
  deanonymize(sessionId: string, text: string): Promise<DeanonymizeResult>;
  deleteSession(sessionId: string): Promise<void>;
  reveal(sessionId: string): Promise<void>;
  copyFile(sessionId: string): Promise<void>;
  copyText(sessionId: string, input: string): Promise<void>;
}

export interface ReviewAdvisory {
  span: { start: number; end: number };
  sensitivity: "sensitive" | "not_sensitive" | "uncertain";
  category: "person" | "organization" | "location" | null;
  suggestion: "protect" | "keep" | "review" | "abstain";
}

export interface CaseSelection {
  caseId: string;
  generation: number;
}

export interface CaseSummary {
  id: string;
  name: string;
  activeRevision: string;
  lastUsedAt: number;
}

export type DocumentRecord =
  | { id: string; error: ServiceError; state?: never }
  | {
    id: string;
    error: null;
    revisionId: string;
    state: "pending" | "ready" | "published" | "attention" | "aborted";
    sourceName: string;
    destinationPath: string;
    processedAt: number;
    format: string;
    outputFormat?: string;
    substitutions: number | null;
    canEditMappings?: boolean;
    historyHidden?: boolean;
    reviewSnapshotTooLarge?: boolean;
    /** A later export wrote over the file of this copy. */
    replaced?: boolean;
    /** The copy of this case which that file holds now. */
    replacedBy?: string;
    /** A names review was saved with this copy. */
    namesReview?: boolean;
    /** Words the case hid after this copy which it still shows. */
    readableSince?: string[];
  };

export interface CaseView {
  selection: CaseSelection;
  case: CaseSummary;
  mappingCount: number;
  documents: DocumentRecord[];
}

export interface CaseStartup {
  cases: CaseSummary[];
  issues: { operationId: string; error: ServiceError }[];
}

export interface CaseReview extends ReviewDraft {
  selection: CaseSelection;
  revisionId: string;
}

export interface ApprovedReview {
  token: string;
  filename: string;
  substitutions: number;
  automaticMasks?: number;
  text: string;
}

export interface ReviewConflict {
  conflict: Pick<ManualSpan, "start" | "end">;
  issue: "identity" | "reversal" | "replacement";
}

export interface PreparedReview {
  stamp: string;
  groupedReview?: GroupedReview[];
  replacements: (ManualSpan & { replacement: string })[];
}

export interface ConfirmedGroupLink {
  span: Pick<ManualSpan, "start" | "end">;
  candidate: number;
}

export type ReviewPreparation = { prepared: PreparedReview } | ReviewConflict;
export type ReviewApproval = ApprovedReview | ReviewPreparation;

export type ImportedDocument =
  | { kind: "review"; review: CaseReview }
  | { kind: "ocr"; page: OcrPreviewPage }
  /** A Word document whose real names may be put back. */
  | { kind: "restore"; restore: WordResult }
  /** A Word document holding replacements of this dossier: what to do? */
  | { kind: "held"; token: number };

export interface WordLeft {
  kind: "image" | "embedded_object" | "chart_workbook" | "unread_part" | "signature";
  count: number;
}

/** A replacement still in the copy, in its sentence. */
export interface WordRemaining { before: string; written: string; after: string }

/** What restoring a Word document would do. Its path stays native. */
export interface WordResult {
  token: number;
  name: string;
  values: { value: string; count: number }[];
  /** Each link is a replacement and the real value it stands for. */
  doubts: { id: number; before: string; written: string; after: string; choices: string[]; links: [string, string][] }[];
  untreated: WordLeft[];
  remaining: WordRemaining[];
  conflicts: number;
}

export type WordAnswer = { id: number; choice: number };
export type WordSaved = { remaining: WordRemaining[]; conflicts: number };

export type ImportProgress = {
  selection: CaseSelection;
  importId: number;
  stage: "identify" | "review" | "ocr" | "nemo" | "nemo_detect" | "nemo_validate" | "nemo_augment";
  completed?: number;
  total?: number;
  backend?: "cpu" | "cuda";
  retries?: number;
  retryReason?: "cuda_memory" | "cuda_fallback" | "invalid_validation_response"
    | "duplicate_validation_aliases" | "augmentation_grounding";
  elapsedMs?: number;
};

export type CaseDropEvent =
  | { status: "started"; selection: CaseSelection }
  | { status: "finished"; selection: CaseSelection; result: { Ok: ImportedDocument } | { Err: ServiceError | { nemo_failure: unknown } } };

export type OcrRotation = 0 | 90 | 180 | 270;

export interface OcrPreviewPage {
  sessionId: number;
  pageVersion: number;
  page: number;
  pageCount: number;
  image: string;
  lines: { text: string; bounds: [number, number, number, number] }[];
  tatr?: { status: string; detected: number; proposals: number; corroborated: number; issues?: string[]; previewOcrCells?: number; splitLines?: number; adjustedGrids?: number; contrastGrids?: number; rectangularGrids?: number; bandedGrids?: number; nativeGrids?: number; quantityRows?: number; quantityExpected?: number };
  tableHints?: { method: "vector" | "slanet" | "tatrVerified" | "tatrCandidate"; rows: number[][]; cells?: (string | null)[][]; spans?: [number, number][][] }[];
  tableReview?: {
    status: "notNeeded" | "geometry" | "unsupportedOrientation" | "modelMissing" | "modelInvalid"
      | "noTable" | "inferenceFailed" | "unverifiedCells" | "reconstructed";
    attempts: number;
    rows: number;
    columns: number;
    assigned: number;
    native: number;
    rechecks: number;
    cellReads?: number;
    guided?: boolean;
    recropSkipped?: "noReliableExtent" | "notUsefulSize" | "alreadyTried";
    details?: ({
      region: "contentBand" | "textExtent" | "fullPage" | "predictedTable" | "alignedRows";
      sourcePixels: [number, number];
      fittedPixels: [number, number];
      paddedPixels: [number, number];
      predictedCells: number | null;
      predictedSpans: number | null;
      usableBoxes: number | null;
      reason: string | null;
    } | null)[];
  };
  pageKind?: "native" | "scanned" | "mixed" | "indeterminate";
  coverage?: "needs_review" | "not_processed";
  notices?: string[];
  structure?: {
    // The Rust response projects this array to lines in the same order.
    lines: { source: "native" | "ocr" }[];
    text?: string;
    coverage?: "verifiedNative" | "unverified" | "needsReview";
    layout?: "lines" | "columns" | "tableCandidate" | "ambiguous";
    notices?: ("noText" | "unreadableRegion" | "invalidGeometry" | "ambiguousLayout" | "unverifiedTable" | "analysisLimit" | "conflictingSources")[];
  } | null;
  orientation?: {
    applied: OcrRotation;
    predicted?: OcrRotation | null;
    confidence?: number | null;
    status: "automatic" | "uncertain" | "manual" | "unavailable";
  } | null;
}

export interface OcrApprovalPage {
  page: number;
  pageVersion: number;
  text: string;
  resolution: "transcribed" | "omitted";
}

export interface CaseBackend {
  /** Only in the native application. */
  update?: UpdateBackend;
  initialize(recover: boolean): Promise<CaseStartup>;
  create(name: string): Promise<CaseView>;
  open(caseId: string | null): Promise<CaseView | null>;
  rename(selection: CaseSelection, name: string): Promise<CaseSummary>;
  delete(caseId: string): Promise<void>;
  history(selection: CaseSelection): Promise<CaseView>;
  reopenMappings?(selection: CaseSelection, operationId: string): Promise<CaseReview>;
  modelStatus(): Promise<ModelStatus>;
  setModelPreferences?(preferences: ModelPreferences): Promise<void>;
  downloadModels(kind: ModelKind): Promise<void>;
  /** The one-click installation of the names version. */
  modelInstallation?(): Promise<ModelInstallation>;
  installModels?(): Promise<void>;
  cancelModelInstallation?(): Promise<void>;
  importModelsFolder?(): Promise<boolean>;
  importModelPack(kind: ModelKind): Promise<boolean>;
  ocrPreviewPage?(selection: CaseSelection, page: number, rotation: OcrRotation | undefined, sessionId: number, resetRotation?: boolean): Promise<OcrPreviewPage>;
  closeOcrPreview?(selection: CaseSelection, sessionId: number): Promise<void>;
  approveOcrReview?(selection: CaseSelection, sessionId: number, pages: OcrApprovalPage[]): Promise<CaseReview>;
  pickDocument(selection: CaseSelection): Promise<ImportedDocument | null>;
  cancelImport(selection: CaseSelection, importId: number): Promise<boolean>;
  onImportProgress(handler: (event: ImportProgress) => void): Promise<() => void>;
  review(selection: CaseSelection, token: string | null): Promise<CaseReview | null>;
  assistance?: ReviewAssistance;
  /** Only in builds with the name dictionary. One call replaces the whole review. */
  decideNames?(selection: CaseSelection, token: string, revision: string, nameDecisions: NameAction[],
    decisions: (ReviewDecision | { action: "automatic" })[]): Promise<NameDecisionResult>;
  suggestGroupAlias?(selection: CaseSelection, token: string, groupId: number,
    spans: Pick<ManualSpan, "start" | "end">[], detached: boolean, currentAliases: string[], expectedAlias?: string): Promise<SuggestedReviewAlias>;
  /** Only in builds with the name dictionary. Read only: what hiding these bytes would mask. */
  previewHiddenPassage?(selection: CaseSelection, token: string, revision: string, nameDecisions: NameAction[],
    start: number, end: number): Promise<{ start: number; end: number }[]>;
  /** Read only: what leaving the sensitive value at these bytes would show. */
  previewLeftValue?(selection: CaseSelection, token: string, revision: string, nameDecisions: NameAction[],
    start: number, end: number): Promise<LeftValue>;
  confirmCandidateGroup?(selection: CaseSelection, token: string, groupId: number,
    spans: ConfirmedGroupLink["span"][], edits: ReviewEdits): Promise<ConfirmedGroupLink[]>;
  confirmDraftIdentityGroup?(selection: CaseSelection, token: string, groupId: number,
    spans: MappingEdit["span"][], edits: ReviewEdits): Promise<MappingEdit[]>;
  suggestMappingAlias?(selection: CaseSelection, token: string,
    span: Pick<ManualSpan, "start" | "end">, category: ManualSpan["category"], currentAliases: string[]): Promise<SuggestedReviewAlias>;
  prepareReview?(selection: CaseSelection, token: string, edits: ReviewEdits): Promise<ReviewPreparation>;
  approve(selection: CaseSelection, token: string, edits: ReviewEdits, expectedStamp?: string): Promise<ReviewApproval>;
  resumeReview(selection: CaseSelection, token: string): Promise<void>;
  cancel(selection: CaseSelection, token: string): Promise<void>;
  onDrop(handler: (event: CaseDropEvent) => void): Promise<() => void>;
  /** "Write to the AI", only in the names version. Nothing is written. */
  prepareMessage?(selection: CaseSelection, text: string, answers: MessageAnswer[]): Promise<PreparedMessage>;
  /** Saves the new correspondences, then writes the clipboard. */
  copyMessage?(selection: CaseSelection, token: string, edits: ReviewEdits, left: string[], stamp: string,
    header: "fr" | "en" | null): Promise<void>;
  /** While on, closing the window says that the message is lost. */
  setMessageUnsaved?(unsaved: boolean): Promise<void>;
  saveReviewDiagnostic?(selection: CaseSelection, token: string, advanced?: boolean, clientProjection?: FrontendGroupProjection): Promise<boolean>;
  exportFile(selection: CaseSelection, token: string, filename: string): Promise<DocumentRecord | null>;
  verify(selection: CaseSelection, operationId: string): Promise<void>;
  reveal(selection: CaseSelection, operationId: string): Promise<void>;
  setExportHistoryHidden?(selection: CaseSelection, operationId: string, hidden: boolean): Promise<CaseView>;
  copyFile(selection: CaseSelection, operationId: string): Promise<void>;
  restore(selection: CaseSelection, text: string): Promise<DeanonymizeResult>;
  copyText(selection: CaseSelection, text: string): Promise<void>;
  pickWordRestore?(selection: CaseSelection): Promise<ImportedDocument | null>;
  /** While on, a Word document dropped on the window is restored, not imported. */
  setWordDrop?(selection: CaseSelection, on: boolean): Promise<void>;
  openHeldWord?(selection: CaseSelection, token: number, restore: boolean): Promise<ImportedDocument>;
  saveWordRestore?(selection: CaseSelection, token: number, answers: WordAnswer[]): Promise<WordSaved | null>;
  revealWordRestore?(selection: CaseSelection, token: number): Promise<void>;
}

export type BackendConnection = WorkspaceBackend | { info: BackendInfo; cases: CaseBackend };

/** What the message screen asks before the names review can settle it. */
export interface MessageQuestion {
  id: string;
  /** `near`: almost a known name. `taken`: a replacement of the case which may
   * be someone's real name. `lower`: a name written without its capital. */
  kind: "near" | "taken" | "lower" | "file";
  typed: string;
  known?: string;
}

/** A message prepared by the native side. Never stored. */
export interface PreparedMessage {
  review: CaseReview;
  questions: MessageQuestion[];
  /** Words the review leaves visible which the user must still decide about. */
  suspects: string[];
  /** Replacement names of the case which were typed, and are kept. */
  kept: string[];
}

export type MessageAnswer = { id: string; yes: boolean };
