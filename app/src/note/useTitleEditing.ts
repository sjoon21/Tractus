import { useCallback } from "react";
import { api, errDetail, errText } from "../api";
import type { Notify } from "../App";
import { EDIT_BLOCKED } from "../remove";
import type { EditQueue } from "./useEditQueue";
import type { NoteData } from "./useNoteData";

export function useTitleEditing({ id, data, queue, notify, onChanged }: { id: string; data: NoteData; queue: EditQueue; notify: Notify; onChanged: () => void }) {
  const { confirmed, patchView, patchConfirmed } = data;
  const { isBlocked, run } = queue;
  return useCallback(
    (title: string) => {
      if (isBlocked()) return notify({ text: EDIT_BLOCKED, error: true });
      const before = confirmed.current?.info.title ?? "";
      const setTitle = (x: string) => patchView((d) => ({ ...d, info: { ...d.info, title: x } }));
      setTitle(title);
      void run(() => api.noteTitle(id, title))
        .then((saved) => {
          if (saved === undefined) throw new Error(EDIT_BLOCKED);
          patchConfirmed((d) => ({ ...d, info: { ...d.info, title: saved } }));
          setTitle(saved);
          onChanged();
        })
        .catch((e) => {
          setTitle(before);
          notify({ text: errText(e), detail: errDetail(e), error: true });
        });
    },
    [id, isBlocked, run, confirmed, patchView, patchConfirmed, notify, onChanged],
  );
}
