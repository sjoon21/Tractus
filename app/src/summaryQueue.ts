import type { SummarySpec } from "./summaries";

export interface QueueState {
  current: SummarySpec | null;
  pending: SummarySpec[];
  finished: number;
  total: number;
  failed: SummarySpec | null;
}

export const IDLE_QUEUE: QueueState = { current: null, pending: [], finished: 0, total: 0, failed: null };

export function queueStart(s: QueueState, specs: SummarySpec[]): QueueState {
  if (s.current || specs.length === 0) return s;
  return { current: specs[0], pending: specs.slice(1), finished: 0, total: specs.length, failed: null };
}

export function queueAdvance(s: QueueState): QueueState {
  if (!s.current) return s;
  const [next, ...rest] = s.pending;
  return { ...s, current: next ?? null, pending: rest, finished: s.finished + 1 };
}

export function queueFail(s: QueueState): QueueState {
  return s.current ? { ...s, current: null, pending: [], failed: s.current } : s;
}

export function queueLabel(s: QueueState): string | null {
  if (!s.current) return null;
  return s.total > 1 ? `${s.finished + 1} / ${s.total} · ${s.current.label}` : s.current.label;
}
