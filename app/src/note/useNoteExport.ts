import { save } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useState } from "react";
import { api, errText, type MeetingDetail } from "../api";
import type { Notify } from "../App";
import type { ExportPick } from "../ExportDialog";
import { exportItems, PICK_FORMATS, type ExportItem } from "../exportPick";
import { t } from "../i18n";
import { baseName, exportFilename, segText, type EXPORT_FORMATS } from "../lib";
import { flushMemos } from "../memo";
import { sendToObsidian } from "../obsidian";
import { printDoc } from "../print";
import type { SummaryDoc } from "../summaries";

export function useNoteExport({ id, detail, memoNote, selectedSummary, serial, notify }: { id: string; detail: MeetingDetail | null; memoNote: boolean; selectedSummary: SummaryDoc | null; serial: (task: () => Promise<void>) => Promise<void>; notify: Notify }) {
  const [printNonce, setPrintNonce] = useState(0);
  useEffect(() => {
    if (!printNonce) return;
    const id = requestAnimationFrame(() =>
      Promise.resolve(window.print() as unknown).catch((e) => notify({ text: t("인쇄 창을 열지 못했습니다: {error}", { error: errText(e) }), error: true })),
    );
    return () => cancelAnimationFrame(id);
  }, [printNonce, notify]);
  const printable = useMemo(() => (printNonce && detail ? printDoc(detail, selectedSummary) : null), [printNonce > 0, detail, selectedSummary]);

  const [exportPick, setExportPick] = useState<{ f: (typeof EXPORT_FORMATS)[number]; items: ExportItem[] } | null>(null);
  const exportAs = async (f: (typeof EXPORT_FORMATS)[number]) => {
    if (!detail) return;
    if (!PICK_FORMATS.includes(f.format)) return saveExport(f, null);
    let items: ExportItem[];
    try {
      const [docs, templates] = await Promise.all([api.summariesList(id), api.templatesList().catch(() => [])]);
      items = exportItems(docs, templates, {
        memoNote,
        transcript: detail.segments.some((s) => segText(s).trim()),
        memo: !memoNote && (detail.note_memo?.lines ?? []).some((l) => l.text.trim()),
        marks: detail.memos.length > 0,
      });
    } catch (e) {
      return notify({ text: t("내보내지 못했습니다: {error}", { error: errText(e) }), error: true });
    }
    if (items.length === 0) return saveExport(f, { summaries: [], parts: [] });
    setExportPick({ f, items });
  };
  const saveExport = async (f: (typeof EXPORT_FORMATS)[number], pick: ExportPick | null) => {
    if (!detail) return;
    let out: string | null;
    try {
      out = await save({ defaultPath: exportFilename(detail.info.created_at, detail.info.title, f.ext), filters: [{ name: f.label, extensions: [f.ext] }] });
    } catch (e) {
      return notify({ text: t("저장 위치를 고르지 못했습니다: {error}", { error: errText(e) }), error: true });
    }
    if (!out) return;
    const target = out;
    if (!(await flushMemos())) return;
    void serial(async () => {
      try {
        const path = await api.exportMeeting(id, f.format, target, pick);
        notify({ text: t("내보냈습니다 — {file}", { file: baseName(path) }) });
      } catch (e) {
        notify({ text: t("내보내지 못했습니다: {error}", { error: errText(e) }), error: true });
      }
    });
  };

  const toObsidian = async () => {
    if (!(await flushMemos())) return;
    void serial(() => sendToObsidian(id, selectedSummary?.key, notify));
  };

  return { printNonce, setPrintNonce, printable, exportPick, setExportPick, exportAs, saveExport, toObsidian };
}
