import { useCallback, useRef } from "react";
import { api, errText } from "../api";
import { t } from "../i18n";
import { inverseEdits, oneLine, segText, type TextEdit } from "../lib";
import { termFromEdit } from "../vocab";
import type { NoteData } from "./useNoteData";
import type { NoteSaved } from "./useNoteSaved";
import type { EditQueue } from "./useEditQueue";

export function useTextEditing({ id, data, queue, noteSaved, suggestTerms }: { id: string; data: NoteData; queue: EditQueue; noteSaved: NoteSaved; suggestTerms: (all: string[]) => void }) {
  const { confirmed, pend, settle } = data;
  const { setEditError, serial, guard } = queue;
  const undoStack = useRef<TextEdit[][]>([]);
  const persist = useCallback(
    async (edits: TextEdit[], isUndo: boolean, suggest = false) => {
      const before = confirmed.current;
      try {
        const { changed, meeting } = await api.editSegments(id, edits);
        noteSaved(meeting, "text", changed > 0);
        if (changed > 0) {
          if (!isUndo && before) undoStack.current.push(inverseEdits(before.segments, edits));
          const old = suggest && edits.length === 1 ? before?.segments.find((s) => s.id === edits[0].id) : undefined;
          const term = old ? termFromEdit(segText(old), edits[0].text) : null;
          if (term) suggestTerms([term]);
        }
      } catch (e) {
        setEditError(
          edits.length === 1
            ? t("저장하지 못했습니다 (“{text}”): {error}", { text: oneLine(edits[0].text), error: errText(e) })
            : t("저장하지 못했습니다 (대화 {n}개): {error}", { n: edits.length, error: errText(e) }),
        );
        if (isUndo) undoStack.current.push(edits);
      } finally {
        settle(edits);
      }
    },
    [id, confirmed, settle, noteSaved, suggestTerms, setEditError],
  );
  const saveText = useCallback(
    (edits: TextEdit[], suggestTerm = false) => {
      if (!edits.length) return;
      if (guard()) return;
      setEditError(null);
      pend(edits);
      void serial(() => persist(edits, false, suggestTerm));
    },
    [guard, setEditError, pend, serial, persist],
  );
  const undo = useCallback(() => {
    setEditError(null);
    void serial(async () => {
      const inv = undoStack.current.pop();
      if (!inv) return;
      pend(inv);
      await persist(inv, true);
    });
  }, [setEditError, serial, pend, persist]);
  return { saveText, undo, undoStack };
}
