import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useSyncExternalStore } from "react";
import { createAlignStore, type AlignFinish } from "./alignStore";
import type { JobEvent } from "./lib";

export const alignStore = createAlignStore({
  start: (job, noteId) => invoke<void>("job_start", { kind: "align", target: noteId, job }),
  newId: () => crypto.randomUUID(),
});

export function attachAlignJobs(onFinish: (f: AlignFinish) => void): () => void {
  const un = listen<JobEvent>("job", ({ payload }) => alignStore.dispatch(payload));
  const off = alignStore.onFinish(onFinish);
  return () => {
    void un.then((f) => f());
    off();
  };
}

export function useAlign(noteId: string) {
  const job = useSyncExternalStore(alignStore.subscribe, () => alignStore.get(noteId));
  const start = useCallback(() => void alignStore.start(noteId), [noteId]);
  return { job, startAlign: start };
}
