export const INDEX_DEBOUNCE_MS = 60_000;
export const INDEX_MIN_GAP_MS = 300_000;

export interface IndexSchedulerDeps {
  isBusy: () => boolean;
  run: () => Promise<boolean>;
  onDone: () => void;
  onError: (e: unknown) => void;
  setTimer: (fn: () => void, ms: number) => unknown;
  clearTimer: (handle: unknown) => void;
  debounceMs?: number;
  minGapMs?: number;
  now?: () => number;
}

export interface IndexScheduler {
  touch: () => void;
  cancel: () => void;
}

export function createIndexScheduler(deps: IndexSchedulerDeps): IndexScheduler {
  const wait = deps.debounceMs ?? INDEX_DEBOUNCE_MS;
  const gap = deps.minGapMs ?? INDEX_MIN_GAP_MS;
  const now = deps.now ?? Date.now;
  let lastDone: number | null = null;
  let timer: unknown = null;
  let running = false;
  let dirty = false;

  const disarm = () => {
    if (timer !== null) deps.clearTimer(timer);
    timer = null;
  };
  const arm = () => {
    disarm();
    const sinceDone = lastDone === null ? gap : now() - lastDone;
    timer = deps.setTimer(() => void fire(), Math.max(wait, gap - sinceDone));
  };

  async function fire(): Promise<void> {
    timer = null;
    if (!dirty || running) return;
    if (deps.isBusy()) return arm();
    running = true;
    dirty = false;
    let failed = false;
    try {
      if (await deps.run()) {
        lastDone = now();
        deps.onDone();
      } else dirty = true;
    } catch (e) {
      failed = true;
      dirty = true;
      deps.onError(e);
    } finally {
      running = false;
    }
    if (dirty && !failed && timer === null) arm();
  }

  return {
    touch() {
      dirty = true;
      if (!running) arm();
    },
    cancel() {
      dirty = false;
      disarm();
    },
  };
}
