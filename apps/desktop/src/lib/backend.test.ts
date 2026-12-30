import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke, isTauri } from "@tauri-apps/api/core";
import cases from "../../../../tests/fixtures/restoration.json";
import sessions from "../../../../tests/fixtures/sessions.json";
import { connectBackend, messageFor } from "./backend";
import { createBrowserBackend } from "./browserMock";
import type { BackendInfo } from "../types/workspace";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: vi.fn() }));

afterEach(() => vi.resetAllMocks());

describe("backend bridge", () => {
  it("uses an explicit browser preview in development", async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    const backend = await connectBackend();
    expect(backend.info.mode).toBe("browser_preview");
    if ("cases" in backend) throw new Error("Expected synthetic backend");
    expect(await backend.listSessions()).toEqual(sessions.map(({ summary }) => summary));
    expect(invoke).not.toHaveBeenCalled();
  });

  it("rejects standalone browser use in a production build", async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    vi.stubEnv("DEV", false);
    try {
      await expect(connectBackend()).rejects.toBe("operation_unavailable");
    } finally {
      vi.unstubAllEnvs();
    }
  });

  it("never falls back when a native invocation fails", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockRejectedValueOnce("IPC failed");
    await expect(connectBackend()).rejects.toBe("IPC failed");
  });

  it("connects the real mode and binds native operations to the selected revision", async () => {
    const info: BackendInfo = {
      mode: "native_experimental", local_only: true, real_document_processing: true,
      reveal_mock_file: false, copy_mock_file: false, copy_text: true,
    };
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockResolvedValueOnce(info);
    const backend = await connectBackend();
    if (!("cases" in backend)) throw new Error("Expected persistent backend");
    const selection = { caseId: "case-a", generation: 42 };
    await backend.cases.initialize(false);
    await backend.cases.open(selection.caseId);
    await backend.cases.restore(selection, "Réponse");
    await backend.cases.resumeReview(selection, "operation-id");
    await backend.cases.exportFile(selection, "operation-id", "source.anon.txt");
    await backend.cases.copyText(selection, "Réponse");
    expect(invoke).toHaveBeenCalledWith("initialize_cases", { recover: false });
    expect(invoke).toHaveBeenCalledWith("open_case", { caseId: "case-a" });
    expect(invoke).toHaveBeenCalledWith("deanonymize_text", { selection, text: "Réponse" });
    expect(invoke).toHaveBeenCalledWith("resume_txt_review", { selection, token: "operation-id" });
    expect(invoke).toHaveBeenCalledWith("export_txt", { selection, token: "operation-id", filename: "source.anon.txt" });
    expect(invoke).toHaveBeenCalledWith("copy_text_to_clipboard", { selection, text: "Réponse" });
    expect("pickFile" in backend).toBe(false);
  });

  it("passes explicit session IDs through the native bridge", async () => {
    const info: BackendInfo = {
      mode: "native_mock", local_only: true, real_document_processing: false,
      reveal_mock_file: true, copy_mock_file: true, copy_text: true,
    };
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockResolvedValueOnce(info);
    const backend = await connectBackend();
    if ("cases" in backend) throw new Error("Expected synthetic backend");
    await backend.deanonymize("contrat", "Camille Laurent");
    await backend.deleteSession("contrat");
    await backend.reveal("contrat");
    await backend.copyFile("contrat");
    await backend.copyText("contrat", "Camille Laurent");
    expect(vi.mocked(invoke).mock.calls).toEqual([
      ["get_backend_info"],
      ["deanonymize_text", { sessionId: "contrat", text: "Camille Laurent" }],
      ["delete_session", { sessionId: "contrat" }],
      ["reveal_in_folder", { sessionId: "contrat" }],
      ["copy_file_to_clipboard", { sessionId: "contrat" }],
      ["copy_text_to_clipboard", { sessionId: "contrat", text: "Camille Laurent" }],
    ]);
  });
});

describe("shared mock contract", () => {
  it.each(cases)("matches the Rust fixture for $session_id: $input", async (fixture) => {
    const backend = createBrowserBackend(0);
    const result = await backend.deanonymize(fixture.session_id, fixture.input);
    expect(result.plain_text).toBe(fixture.plain_text);
    expect(result.restored_count).toBe(fixture.restored_count);
    expect(result.segments.map((segment) => segment.text).join("")).toBe(result.plain_text);
    expect(result.segments.filter((segment) => segment.original_pseudonym !== null))
      .toHaveLength(fixture.restored_count);
  });

  it("creates and removes sessions and reports unsupported operations", async () => {
    const backend = createBrowserBackend(0);
    const added = await backend.processFileName!("Pièce.TXT");
    expect(added).toMatchObject({ id: "demo-1", file_kind: "txt", anonymized_filename: "DEMONSTRATION-1.txt" });
    expect(Number.isFinite(Date.parse(added.created_at))).toBe(true);
    await expect(backend.processFileName!("Pièce.pdf")).rejects.toBe("unsupported_file");
    await expect(backend.copyFile(added.id)).rejects.toBe("operation_unavailable");
    await backend.deleteSession(added.id);
    await expect(backend.reveal(added.id)).rejects.toBe("session_not_found");
    expect(await backend.listSessions()).toHaveLength(3);
  });
});

describe("a refused copy", () => {
  it("says which check failed, from a fixed code only", () => {
    expect(messageFor({ check_failed: "preview.note_lost" }, "x", true))
      .toContain("[integrity / preview.note_lost]");
    for (const check_failed of ["M. Exemple", "preview.12 rue", "preview.note_lost Exemple", 3]) {
      expect(messageFor({ check_failed }, "x", true)).not.toContain("integrity /");
    }
  });
});
