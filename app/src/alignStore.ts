import { APP_ERROR, IDLE_JOB, jobReduce, type JobEvent, type JobState } from "./lib";

export interface AlignFinish {
  noteId: string;
  ok: boolean;
  state: JobState;
}

export interface AlignDeps {
  start: (job: string, noteId: string) => Promise<void>;
  newId: () => string;
  cancel?: (job: string) => Promise<void>;
}

export function createAlignStore(deps: AlignDeps) {
  const states = new Map<string, JobState>();
  const jobs = new Map<string, string>();
  const subs = new Set<() => void>();
  const finishSubs = new Set<(f: AlignFinish) => void>();

  const get = (noteId: string): JobState => states.get(noteId) ?? IDLE_JOB;
  const put = (noteId: string, s: JobState) => {
    states.set(noteId, s);
    subs.forEach((f) => f());
  };
  const finish = (noteId: string, ok: boolean) => {
    const state = get(noteId);
    finishSubs.forEach((f) => f({ noteId, ok, state }));
  };

  return {
    get,
    subscribe(fn: () => void): () => void {
      subs.add(fn);
      return () => void subs.delete(fn);
    },
    onFinish(fn: (f: AlignFinish) => void): () => void {
      finishSubs.add(fn);
      return () => void finishSubs.delete(fn);
    },
    async start(noteId: string): Promise<boolean> {
      if (get(noteId).running) return false;
      const job = deps.newId();
      jobs.set(job, noteId);
      put(noteId, { ...IDLE_JOB, running: true });
      try {
        await deps.start(job, noteId);
      } catch (e) {
        jobs.delete(job);
        put(noteId, { ...IDLE_JOB, error: e instanceof Error ? e.message : String(e), errorCode: APP_ERROR });
        finish(noteId, false);
      }
      return true;
    },
    cancel(noteId: string): void {
      const job = [...jobs].find(([, n]) => n === noteId)?.[0];
      if (job) void deps.cancel?.(job)?.catch(() => {});
    },
    dispatch(ev: JobEvent): void {
      const noteId = jobs.get(ev.job);
      if (!noteId) return;
      const next = jobReduce(get(noteId), ev);
      put(noteId, next);
      if (ev.event !== "exit") return;
      jobs.delete(ev.job);
      finish(noteId, ev.code === 0 && next.meetingId !== null && !next.running);
    },
  };
}

export type AlignStore = ReturnType<typeof createAlignStore>;
