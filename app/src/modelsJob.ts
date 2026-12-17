import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";
import { errFull } from "./api";
import { downloadReduce, IDLE_DOWNLOAD, type DownloadAction, type DownloadState, type ModelsEvent, type PlanItem } from "./models";

let state: DownloadState = IDLE_DOWNLOAD;
let jobId: string | null = null;
const subs = new Set<() => void>();

const dispatch = (a: DownloadAction) => {
  state = downloadReduce(state, a);
  subs.forEach((f) => f());
};

const subscribe = (f: () => void) => {
  subs.add(f);
  return () => void subs.delete(f);
};

export const useDownload = (): DownloadState => useSyncExternalStore(subscribe, () => state);

export async function startDownload(plan: PlanItem[]): Promise<void> {
  if (state.running || plan.length === 0) return;
  const job = crypto.randomUUID();
  jobId = job;
  dispatch({ type: "start", plan });
  try {
    await invoke("models_download", { job, ids: plan.map((p) => p.id), preset: null });
  } catch (e) {
    dispatch({ type: "failed", message: errFull(e) });
  }
}

export function cancelDownload(): void {
  if (!state.running) return;
  dispatch({ type: "cancel" });
  invoke("models_cancel").catch(() => {});
}

export function attachModelsJobs(onFinish: (s: DownloadState) => void): () => void {
  const un = listen<ModelsEvent & { kind?: string }>("job", ({ payload }) => {
    if (payload.kind !== "models" || payload.job !== jobId) return;
    dispatch({ type: "event", ev: payload });
    if (payload.event === "exit") onFinish(state);
  });
  return () => void un.then((f) => f());
}
