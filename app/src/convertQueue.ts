export interface ConvertQueue {
  current: string | null;
  pending: string[];
  finished: number;
  total: number;
}

export const IDLE_CONVERT: ConvertQueue = { current: null, pending: [], finished: 0, total: 0 };

export function convertEnqueue(s: ConvertQueue, ids: readonly string[]): ConvertQueue {
  const have = new Set([s.current, ...s.pending]);
  const fresh = ids.filter((id, i) => !have.has(id) && ids.indexOf(id) === i);
  if (fresh.length === 0) return s;
  if (s.current === null) return { current: fresh[0], pending: fresh.slice(1), finished: 0, total: fresh.length };
  return { ...s, pending: [...s.pending, ...fresh], total: s.total + fresh.length };
}

export function convertAdvance(s: ConvertQueue): ConvertQueue {
  if (s.current === null) return s;
  const [next, ...rest] = s.pending;
  return next === undefined ? IDLE_CONVERT : { current: next, pending: rest, finished: s.finished + 1, total: s.total };
}

export function convertSlot(s: ConvertQueue, id: string, currentRunning: boolean): "running" | "queued" | null {
  if (s.current === id) return currentRunning ? "running" : "queued";
  return s.pending.includes(id) ? "queued" : null;
}

export const convertProgress = (s: ConvertQueue): { n: number; total: number } | null => (s.current !== null && s.total > 1 ? { n: s.finished + 1, total: s.total } : null);
