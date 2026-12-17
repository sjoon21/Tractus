import { useCallback, useEffect, useRef, useState } from "react";
import { useJob, type MeetingInfo } from "./api";
import type { Notify } from "./App";
import type { AttachTarget } from "./attach";
import { t } from "./i18n";
import { errorView, JOB_ERROR } from "./lib";
import { CONVERTED } from "./recorded";

export type WaitItem = { dir: string; target: AttachTarget | null };

export function useTranscribeQueue({
  notify,
  refresh,
  openMeeting,
  markNoteStale,
  isRecording,
  failureHidden,
  onConverted,
}: {
  notify: Notify;
  refresh: () => Promise<MeetingInfo[] | undefined | void>;
  openMeeting: (id: string) => void;
  markNoteStale: (id: string) => void;
  isRecording: () => boolean;
  failureHidden: () => boolean;
  onConverted?: (id: string) => void;
}) {
  const current = useRef<WaitItem | null>(null);
  const job = useJob((meetingId) => {
    onConverted?.(meetingId);
    const target = current.current?.target;
    if (target && target.id === meetingId) markNoteStale(meetingId);
    if (!isRecording()) return void refresh().then(() => openMeeting(meetingId));
    void refresh().then((ms) => notify({ text: CONVERTED((ms || []).find((m) => m.id === meetingId)?.title ?? ""), action: { label: t("열기"), run: () => openMeeting(meetingId) } }));
  });
  const [waitList, setWaitList] = useState<WaitItem[]>([]);

  const enqueue = useCallback((dir: string, target: AttachTarget | null = null) => {
    setWaitList((l) => (l.some((x) => x.dir === dir) ? l : [...l, { dir, target }]));
  }, []);

  const startNext = useCallback(() => {
    const [next, ...rest] = waitList;
    if (!next) return;
    setWaitList(rest);
    current.current = next;
    void job.startJob("transcribe", next.dir, next.target?.id);
  }, [waitList, job.startJob]);

  const forget = useCallback((dir: string) => {
    if (current.current?.dir === dir) current.current = null;
  }, []);

  const waitRef = useRef(waitList);
  waitRef.current = waitList;
  const hidden = useRef(failureHidden);
  hidden.current = failureHidden;
  useEffect(() => {
    if (job.job.running || !job.job.error || !(waitRef.current.length > 0 || hidden.current())) return;
    const e = errorView(job.job.error, job.job.errorCode, JOB_ERROR.transcribe);
    notify({ text: e.text, detail: e.detail, error: true });
  }, [job.job.running, job.job.error, job.job.errorCode, notify]);

  return { job: job.job, waitList, waitDir: waitList[0]?.dir ?? null, enqueue, startNext, forget, current };
}
