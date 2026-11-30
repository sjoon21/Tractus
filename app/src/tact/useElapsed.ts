import { useEffect, useState } from "react";

/** key(단계)가 바뀐 뒤 지난 ms. running일 때만 1초마다 고치고, 아니면 0 */
export function useElapsed(key: unknown, running: boolean): number {
  const [at, setAt] = useState(() => ({ key, start: Date.now(), now: Date.now() }));
  if (at.key !== key) setAt({ key, start: Date.now(), now: Date.now() }); // 렌더 중 맞추기: 새 단계는 0부터
  useEffect(() => {
    if (!running) return;
    const id = setInterval(() => setAt((p) => ({ ...p, now: Date.now() })), 1000);
    return () => clearInterval(id);
  }, [running, key]);
  return running && at.key === key ? at.now - at.start : 0;
}
