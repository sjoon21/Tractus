import type { Notify } from "../App";
import { useEditQueue } from "./useEditQueue";
import { useEditSeq } from "./useEditSeq";
import { useGlossarySuggest } from "./useGlossarySuggest";
import { useMarksEditing } from "./useMarksEditing";
import { useMemoSync } from "./useMemoSync";
import { useNoteData } from "./useNoteData";
import { useNoteSaved } from "./useNoteSaved";
import { useSpeakerEditing } from "./useSpeakerEditing";
import { useTextEditing } from "./useTextEditing";
import { useTitleEditing } from "./useTitleEditing";

export function useNote({ id, summaryStale, notify, onEdited, onChanged }: { id: string; summaryStale: boolean; notify: Notify; onEdited?: (id: string, updatedAt: string) => void; onChanged: () => void }) {
  const data = useNoteData();
  const queue = useEditQueue(id);
  const seq = useEditSeq(summaryStale);
  const noteSaved = useNoteSaved({ id, data, seq, onEdited });
  const suggestTerms = useGlossarySuggest(notify);
  const text = useTextEditing({ id, data, queue, noteSaved, suggestTerms });
  const speakers = useSpeakerEditing({ id, data, queue, notify });
  const saveMarks = useMarksEditing({ id, data, queue, notify });
  const renameNote = useTitleEditing({ id, data, queue, notify, onChanged });
  const memo = useMemoSync({ id, data, noteSaved, notify });
  return { data, queue, seq, noteSaved, suggestTerms, text, speakers, saveMarks, renameNote, memo };
}
export type Note = ReturnType<typeof useNote>;
