import { useEffect, useState } from "react";

export function useElapsed(key: unknown, running: boolean): number {
  const [at, setAt] = useState(() => ({ key, start: Date.now(), now: Date.now() }));
  if (at.key !== key) setAt({ key, start: Date.now(), now: Date.now() });
  useEffect(() => {
    if (!running) return;
    const id = setInterval(() => setAt((p) => ({ ...p, now: Date.now() })), 1000);
    return () => clearInterval(id);
  }, [running, key]);
  return running && at.key === key ? at.now - at.start : 0;
}
