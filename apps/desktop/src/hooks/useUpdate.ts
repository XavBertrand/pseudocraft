import { useCallback, useEffect, useRef, useState } from "react";
import type { UpdateBackend, UpdateStatus } from "../types/update";

const working = ["checking", "downloading", "preparing"];

/** The update state, shared by the banner and the settings. */
export function useUpdate(backend: UpdateBackend | undefined) {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  /** The version put off for this session. */
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [saveFailed, setSaveFailed] = useState(false);
  const asked = useRef(0);
  const answered = useRef(0);

  const ask = useCallback(async (question: () => Promise<UpdateStatus>) => {
    const mine = ++asked.current;
    const next = await question();
    // An earlier question answered late must not undo a later one.
    if (mine < answered.current) return;
    answered.current = mine;
    setStatus(next);
  }, []);

  useEffect(() => {
    // Nothing is shown when the state cannot be read.
    if (backend) void ask(() => backend.status()).catch(() => {});
  }, [backend, ask]);

  const busy = status !== null && working.includes(status.state);
  useEffect(() => {
    if (!backend || !busy) {
      setCancelling(false);
      return;
    }
    let watching = true;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try { await ask(() => backend.status()); } catch { /* Asked again below. */ }
      if (watching) timer = setTimeout(() => void poll(), 200);
    };
    timer = setTimeout(() => void poll(), 200);
    return () => { watching = false; clearTimeout(timer); };
  }, [backend, busy, ask]);

  if (!backend || !status || status.state === "unavailable") return null;
  const act = (question: () => Promise<UpdateStatus>) => void ask(question).catch(() => {});
  return {
    status, dismissed, cancelling, saveFailed,
    check: () => act(() => backend.check()),
    download: () => { setDismissed(null); act(() => backend.download()); },
    cancel: () => { setCancelling(true); act(() => backend.cancel()); },
    dismiss: () => { if (status.state === "available") setDismissed(status.version); },
    setCheckAtStartup(enabled: boolean) {
      setSaveFailed(false);
      void ask(() => backend.setCheckAtStartup(enabled)).catch(() => setSaveFailed(true));
    },
  };
}

export type Update = NonNullable<ReturnType<typeof useUpdate>>;
