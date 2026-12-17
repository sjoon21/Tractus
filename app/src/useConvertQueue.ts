import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { MeetingInfo } from "./api";
import type { Notify } from "./App";
import type { Decision } from "./caps";
import { attachConvertJobs, convertStore, useConvertJob } from "./convertJobs";
import { convertAdvance, convertEnqueue, convertProgress, convertSlot, IDLE_CONVERT, type ConvertQueue } from "./convertQueue";
import { t } from "./i18n";
import { errorView, JOB_ERROR, warningText } from "./lib";
import { CONVERT_FAIL, CONVERT_PAUSED, CONVERTED, isRecorded, recordedIds } from "./recorded";

export function useConvertQueue({
  meetings,
  convertGate,
  notify,
  notifyBlocked,
  refresh,
  openMeeting,
  isViewing,
  onConverted,
}: {
  meetings: MeetingInfo[];
  convertGate: () => Decision;
  notify: Notify;
  notifyBlocked: (gate: Decision) => void;
  refresh: () => Promise<unknown>;
  openMeeting: (id: string) => void;
  isViewing: (noteId: string) => boolean;
  onConverted?: (id: string) => void;
}) {
  const [queue, setQueue] = useState<ConvertQueue>(IDLE_CONVERT);
  const job = useConvertJob(queue.current);
  const converting = queue.current !== null;
  const running = converting && job.running;
  const meetingsRef = useRef(meetings);
  meetingsRef.current = meetings;
  const preempted = useRef<string | null>(null);
  const started = useRef<string | null>(null);

  const tryStart = useCallback(
    (listLoaded: boolean, canStart: boolean) => {
      const id = queue.current;
      if (id === null) {
        started.current = null;
        return;
      }
      if (started.current === id || !listLoaded) return;
      const note = meetingsRef.current.find((m) => m.id === id);
      if (!note || !isRecorded(note)) return setQueue(convertAdvance);
      if (!canStart) return;
      started.current = id;
      void convertStore.start(id);
    },
    [queue],
  );

  useEffect(
    () =>
      attachConvertJobs(({ noteId, ok, state }) => {
        if (preempted.current === noteId) {
          preempted.current = null;
          if (!ok) {
            started.current = null;
            return;
          }
        }
        const title = meetingsRef.current.find((m) => m.id === noteId)?.title ?? "";
        if (ok) {
          onConverted?.(noteId);
          notify({ text: CONVERTED(title), action: isViewing(noteId) ? undefined : { label: t("열기"), run: () => openMeeting(noteId) } });
          state.warnings.forEach((w) => notify({ text: warningText(w) }));
        } else {
          const e = errorView(state.error, state.errorCode, JOB_ERROR.convert);
          notify({ text: CONVERT_FAIL(title, e.text === JOB_ERROR.convert ? "" : `. ${e.text}`), detail: e.detail, error: true });
        }
        void refresh();
        setQueue((q) => (q.current === noteId ? convertAdvance(q) : q));
      }),
    [notify, refresh, openMeeting, isViewing, onConverted],
  );

  const preempt = useCallback(() => {
    if (!running || queue.current === null) return;
    preempted.current = queue.current;
    convertStore.cancel(queue.current);
    notify({ text: CONVERT_PAUSED });
  }, [running, queue, notify]);

  const convertNote = useCallback(
    (id: string) => {
      const gate = convertGate();
      if (!gate.ok) return notifyBlocked(gate);
      setQueue((q) => convertEnqueue(q, [id]));
    },
    [convertGate, notifyBlocked],
  );
  const bulkIds = useMemo(() => recordedIds(meetings), [meetings]);
  const convertAll = useCallback(() => {
    const gate = convertGate();
    if (!gate.ok) return notifyBlocked(gate);
    setQueue((q) => convertEnqueue(q, bulkIds));
  }, [convertGate, notifyBlocked, bulkIds]);

  const slots = useMemo(() => {
    const m = new Map<string, "running" | "queued">();
    for (const id of [queue.current, ...queue.pending]) {
      const slot = id === null ? null : convertSlot(queue, id, running);
      if (id !== null && slot) m.set(id, slot);
    }
    return m;
  }, [queue, running]);
  const slotOf = useCallback((id: string) => convertSlot(queue, id, running), [queue, running]);
  const title = converting ? (meetings.find((m) => m.id === queue.current)?.title ?? "") : "";
  const pct = job.total ? job.done / job.total : null;
  const progress = convertProgress(queue);

  return { queue, job, converting, running, tryStart, preempt, convertNote, convertAll, bulkIds, slots, slotOf, title, pct, progress };
}
export type ConvertQueueApi = ReturnType<typeof useConvertQueue>;
