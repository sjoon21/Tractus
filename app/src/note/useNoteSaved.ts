import { useCallback } from "react";
import type { MeetingDetail } from "../api";
import { indexer } from "../indexer";
import type { EditKind } from "../memo";
import type { EditSeq } from "./useEditSeq";
import type { NoteData } from "./useNoteData";

export function useNoteSaved({ id, data, seq, onEdited }: { id: string; data: NoteData; seq: EditSeq; onEdited?: (id: string, updatedAt: string) => void }) {
  const { commit } = data;
  const { bumpEdit } = seq;
  return useCallback(
    (meeting: MeetingDetail, kind: EditKind, changed = true) => {
      commit(meeting);
      if (!changed) return;
      onEdited?.(id, meeting.info.updated_at ?? "");
      bumpEdit(kind);
      indexer.touch();
    },
    [id, commit, bumpEdit, onEdited],
  );
}
export type NoteSaved = ReturnType<typeof useNoteSaved>;
