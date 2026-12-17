import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";
import { createAlignStore, type AlignFinish } from "./alignStore";
import type { JobEvent, JobState } from "./lib";

export const convertStore = createAlignStore({
  start: (job, noteId) => invoke<void>("convert_note", { id: noteId, job }),
  newId: () => crypto.randomUUID(),
  cancel: (job) => invoke<void>("ask_cancel", { job }),
});

export function attachConvertJobs(onFinish: (f: AlignFinish) => void): () => void {
  const un = listen<JobEvent>("job", ({ payload }) => convertStore.dispatch(payload));
  const off = convertStore.onFinish(onFinish);
  return () => {
    void un.then((f) => f());
    off();
  };
}

export function useConvertJob(noteId: string | null): JobState {
  return useSyncExternalStore(convertStore.subscribe, () => convertStore.get(noteId ?? ""));
}
