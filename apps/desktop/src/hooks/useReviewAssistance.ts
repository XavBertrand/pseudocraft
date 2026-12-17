import { useEffect, useRef, useState } from "react";
import type { CaseSelection, ReviewAssistance, AssistanceKind, AssistanceUpdate } from "../types/workspace";

type Status = AssistanceUpdate["status"] | "idle" | "starting" | "cancelling";
type View = Omit<AssistanceUpdate, "status"> & { status: Status };
const idle: View = { status: "idle" };

export function useReviewAssistance(
  api: ReviewAssistance | undefined, selection: CaseSelection | undefined,
  token: string, kind: AssistanceKind, enabled: boolean, automatic = false,
) {
  const caseId = selection?.caseId;
  const generation = selection?.generation;
  const scope = JSON.stringify([caseId, generation, token]);
  const [request, setRequest] = useState<{ scope: string; budget?: number }>();
  const [view, setView] = useState<{ scope: string; value: View }>();
  const stop = useRef<() => void>(() => {});
  useEffect(() => {
    if (!api || caseId === undefined || generation === undefined || !enabled
        || (!automatic && request?.scope !== scope)) return;
    const selection = { caseId, generation };
    let id: number | undefined;
    let live = true;
    let settled = false;
    let cancelling = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let latest: View = { status: "starting" };
    const publish = (next: View) => {
      latest = next;
      setView({ scope, value: next });
    };
    const cancelNative = async (jobId: number) => {
      try { await api.cancel(selection, token, kind, jobId); } catch { /* Stale scope is already discarded. */ }
      if (live && cancelling) publish({ status: "cancelled", progress: latest.progress });
    };
    stop.current = () => {
      if (!live || settled || cancelling) return;
      cancelling = true;
      clearTimeout(timer);
      publish({ status: "cancelling", progress: latest.progress });
      if (id !== undefined) void cancelNative(id);
    };
    publish(latest);

    async function poll(jobId: number) {
      if (!live || cancelling) return;
      try {
        const next = await api!.poll(selection, token, kind, jobId);
        if (!live || cancelling) return;
        settled = next.status !== "running";
        publish({ ...next, progress: next.progress ?? latest.progress });
        if (!settled) timer = setTimeout(() => void poll(jobId), 250);
      } catch {
        if (live && !cancelling) {
          settled = true;
          publish({ status: "failed", progress: latest.progress });
          void cancelNative(jobId);
        }
      }
    }

    // Give React StrictMode's immediate setup/cleanup probe no native job to own.
    void Promise.resolve().then(async () => {
      if (!live) return;
      if (cancelling) { publish({ status: "cancelled" }); return; }
      try {
        const budget = request?.scope === scope ? request.budget : undefined;
        id = budget === undefined ? await api.start(selection, token, kind) : await api.start(selection, token, kind, budget);
        if (!live || cancelling) { await cancelNative(id); return; }
        void poll(id);
      } catch {
        if (live) publish({ status: cancelling ? "cancelled" : "failed" });
      }
    });
    return () => {
      live = false;
      clearTimeout(timer);
      if (id !== undefined && !settled && !cancelling) void cancelNative(id);
    };
  }, [api, caseId, generation, token, kind, enabled, automatic, request, scope]);

  return {
    ...(enabled && api && view?.scope === scope ? view.value : idle),
    start: (budget?: number) => setRequest({ scope, budget }),
    cancel: () => stop.current(),
  };
}
