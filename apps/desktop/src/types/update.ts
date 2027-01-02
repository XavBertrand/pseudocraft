export type UpdateFailure = "network" | "disk_full" | "not_writable" | "invalid" | "busy" | "other";

/** As the native side says it. Never a URL, a path or a raw error. */
export type UpdateStatus = { check_at_startup: boolean } & (
  | { state: "unavailable" | "idle" | "checking" | "up_to_date" | "check_failed" }
  | { state: "available"; version: string; refused: boolean }
  | { state: "downloading"; version: string; received: number; total: number }
  | { state: "preparing" | "ready"; version: string }
  | { state: "failed"; reason: UpdateFailure }
);

export interface UpdateBackend {
  status(): Promise<UpdateStatus>;
  check(): Promise<UpdateStatus>;
  download(): Promise<UpdateStatus>;
  cancel(): Promise<UpdateStatus>;
  setCheckAtStartup(enabled: boolean): Promise<UpdateStatus>;
}
