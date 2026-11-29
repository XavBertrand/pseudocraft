export type FileKind = "docx" | "xlsx" | "pptx" | "txt";
export type BackendMode = "browser_preview" | "native_mock" | "native_production";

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
  | "operation_unavailable";

export type NativeDropEvent =
  | { status: "started" }
  | { status: "finished"; result: { Ok: SessionSummary } | { Err: ServiceError } };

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
