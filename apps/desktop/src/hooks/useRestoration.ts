import { useEffect, useMemo, useState } from "react";
import { messageFor } from "../lib/backend";
import type { DeanonymizeResult, WorkspaceBackend } from "../types/workspace";

export function useRestoration(backend: WorkspaceBackend | null, sessionId: string, input: string, selection?: number) {
  const request = useMemo(
    () => backend && sessionId && input && (!backend.experimental || selection !== undefined) ? { backend, sessionId, input, selection } : null,
    [backend, sessionId, input, selection],
  );
  const [response, setResponse] = useState<{
    request: typeof request;
    result?: DeanonymizeResult;
    error?: string;
  } | null>(null);

  useEffect(() => {
    setResponse(null);
    if (!request) return;
    let active = true;
    const timer = setTimeout(async () => {
      try {
        const result = await request.backend.deanonymize(request.sessionId, request.input, request.selection);
        if (active) setResponse({ request, result });
      } catch (error) {
        if (active) setResponse({ request, error: messageFor(error, "La restauration locale a échoué.", Boolean(request.backend.experimental)) });
      }
    }, 140);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [request]);

  const current = request && response?.request === request ? response : null;
  return { result: current?.result, error: current?.error, pending: Boolean(request && !current) };
}
