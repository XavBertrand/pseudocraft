import { useEffect, useMemo, useState } from "react";
import { messageFor } from "../lib/backend";
import type { DeanonymizeResult } from "../types/workspace";

export function useRestoration(restore: ((text: string) => Promise<DeanonymizeResult>) | null, input: string, durable = false) {
  const request = useMemo(() => restore && input ? { restore, input } : null, [restore, input]);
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
        const result = await request.restore(request.input);
        if (active) setResponse({ request, result });
      } catch (error) {
        if (active) setResponse({ request, error: messageFor(error, "La restauration locale a échoué.", durable) });
      }
    }, 140);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [request, durable]);

  const current = request && response?.request === request ? response : null;
  return { result: current?.result, error: current?.error, pending: Boolean(request && !current) };
}
