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
  exported?: boolean;
}

export interface DeanonymizeSegment {
  text: string;
  is_restored: boolean;
  original_pseudonym: string | null;
}

export interface DeanonymizeResult {
  plain_text: string;
  segments: DeanonymizeSegment[];
  restored_count: number;
}

export type ServiceError =
  | "unsupported_file"
  | "invalid_selection"
  | "session_not_found"
  | "processing_failed"
  | "clipboard_failed"
  | "folder_unavailable"
  | "operation_unavailable"
  | "model_loading" | "model_missing" | "model_invalid" | "model_initialization"
  | "model_download" | "model_cache"
  | "inference_failed" | "input_limit" | "busy" | "review_pending" | "review_expired"
  | "invalid_review" | "no_substitutions" | "invalid_encoding" | "integrity" | "read_failed"
  | "file_too_large" | "text_too_large" | "local_path_required" | "stale_selection"
  | "export_failed" | "destination_changed" | "original_destination" | "not_exported" | "artifact_changed";

export type NativeDropEvent<T = SessionSummary> =
  | { status: "started" }
  | { status: "finished"; result: { Ok: T } | { Err: ServiceError } };

export type ModelStatus =
  | { state: "loading" | "ready" }
  | { state: "downloading"; received: number; total: number }
  | { state: "failed"; error: ServiceError };

export const categories = {
  person: "Personne", organization: "Organisation", location: "Lieu", address: "Adresse postale",
  email: "Courriel", phone_number: "Téléphone", date: "Date", iban: "IBAN", nir: "Numéro de sécurité sociale",
  siren: "SIREN", siret: "SIRET", username: "Identifiant de connexion", case_id: "Référence de dossier",
  credit_card: "Carte bancaire", bank_account: "Compte bancaire", license_plate: "Immatriculation",
  passport: "Passeport", url: "Lien Internet",
} as const;

export interface ManualSpan {
  start: number;
  end: number;
  category: keyof typeof categories;
}

export interface ReviewDraft {
  token: string;
  filename: string;
  text: string;
  entities: (ManualSpan & { index: number; source: "model" | "rule" | "propagation" | "manual" })[];
}

export interface ReviewEdits {
  excluded: number[];
  added: ManualSpan[];
}

export interface ExperimentalBackend {
  modelStatus(): Promise<ModelStatus>;
  retryModel(): Promise<void>;
  pickReview(): Promise<string | null>;
  review(token: string | null): Promise<ReviewDraft | null>;
  approve(token: string, edits: ReviewEdits): Promise<SessionSummary>;
  cancel(token: string): Promise<void>;
  onDrop(handler: (result: NativeDropEvent<string>) => void): Promise<() => void>;
  select(sessionId: string | null): Promise<number>;
  exportFile(sessionId: string, selection: number): Promise<SessionSummary | null>;
}

export interface WorkspaceBackend {
  info: BackendInfo;
  experimental?: ExperimentalBackend;
  listSessions(): Promise<SessionSummary[]>;
  pickFile?(): Promise<SessionSummary | null>;
  processFileName?(filename: string): Promise<SessionSummary>;
  onNativeDrop?(handler: (result: NativeDropEvent) => void): Promise<() => void>;
  deanonymize(sessionId: string, text: string, selection?: number): Promise<DeanonymizeResult>;
  deleteSession(sessionId: string): Promise<void>;
  reveal(sessionId: string, selection?: number): Promise<void>;
  copyFile(sessionId: string, selection?: number): Promise<void>;
  copyText(sessionId: string, input: string, selection?: number): Promise<void>;
}
