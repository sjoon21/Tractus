import { api } from "./api";
import { createIndexScheduler } from "./indexSchedule";

interface Binding {
  isBusy: () => boolean;
  onError: (e: unknown) => void;
}

let binding: Binding = { isBusy: () => false, onError: () => {} };
const listeners = new Set<() => void>();

export function bindIndexer(b: Binding): () => void {
  binding = b;
  return () => {
    if (binding === b) binding = { isBusy: () => false, onError: () => {} };
  };
}

export function onIndexed(fn: () => void): () => void {
  listeners.add(fn);
  return () => void listeners.delete(fn);
}

export const indexer = createIndexScheduler({
  isBusy: () => binding.isBusy(),
  run: () => api.indexRefresh(),
  onDone: () => listeners.forEach((f) => f()),
  onError: (e) => binding.onError(e),
  setTimer: (fn, ms) => setTimeout(fn, ms),
  clearTimer: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
});
