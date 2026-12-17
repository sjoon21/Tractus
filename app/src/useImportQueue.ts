// Source: vibe use-drop-target.ts, meetily layout.tsx (MIT)
import { useCallback, useEffect, useRef, useState } from "react";
import { useJob } from "./api";
import type { Notify } from "./App";
import { ADDED, failedFile, type AttachTarget } from "./attach";
import type { Decision } from "./caps";
import { t } from "./i18n";
import { baseName, errorView, isImportable, JOB_ERROR } from "./lib";

export function useImportQueue({
  convertGate,
  notify,
  notifyBlocked,
  refresh,
  openMeeting,
  markNoteStale,
  onConverted,
}: {
  convertGate: () => Decision;
  notify: Notify;
  notifyBlocked: (gate: Decision) => void;
  refresh: () => Promise<unknown>;
  openMeeting: (id: string) => void;
  markNoteStale: (id: string) => void;
  onConverted?: (id: string) => void;
}) {
  const [queue, setQueue] = useState<string[]>([]);
  const [importing, setImporting] = useState<string | null>(null);
  const importTarget = useRef<AttachTarget | null>(null);
  const imp = useJob((meetingId, warnings) => {
    void refresh();
    const name = importing ? baseName(importing) : t("파일");
    const dup = warnings.some((w) => w.code === "duplicate");
    if (!dup) onConverted?.(meetingId);
    const into = importTarget.current;
    if (into && !dup && into.id === meetingId) {
      markNoteStale(meetingId);
      return notify({ text: ADDED(into.title, name) });
    }
    notify({ text: dup ? t("이미 텍스트로 변환한 파일입니다 — {name}", { name }) : t("텍스트 변환을 마쳤습니다 — {name}", { name }), action: { label: t("열기"), run: () => openMeeting(meetingId) } });
  });
  const startNext = useCallback(() => {
    const [next, ...rest] = queue;
    if (next === undefined) return;
    setQueue(rest);
    setImporting(next);
    importTarget.current = null;
    void imp.startJob("import", next);
  }, [queue, imp.startJob]);

  useEffect(() => {
    if (!imp.job.running && imp.job.error && importing) {
      const e = errorView(imp.job.error, imp.job.errorCode, JOB_ERROR.import);
      const why = e.text === JOB_ERROR.import ? "" : `. ${e.text}`;
      notify({ text: failedFile(importing, why), detail: e.detail, error: true });
    }
  }, [imp.job.running, imp.job.error, imp.job.errorCode, importing, notify]);

  const gate = useRef(convertGate);
  gate.current = convertGate;
  const enqueue = useCallback(
    (paths: string[]) => {
      const g = gate.current();
      if (!g.ok) return notifyBlocked(g);
      const bad = paths.filter((p) => !isImportable(p));
      if (bad.length) notify({ text: t("가져올 수 없는 형식입니다: {files}", { files: bad.map(baseName).join(", ") }), error: true });
      setQueue((q) => [...q, ...paths.filter((p) => isImportable(p) && !q.includes(p))]);
    },
    [notify, notifyBlocked],
  );

  const startAttach = useCallback(
    (file: string, target: AttachTarget) => {
      importTarget.current = target;
      setImporting(file);
      void imp.startJob("import", file, target.id);
    },
    [imp.startJob],
  );

  const importPct = imp.job.total ? imp.job.done / imp.job.total : null;
  return { imp, queue, importing, importPct, enqueue, startAttach, startNext };
}
