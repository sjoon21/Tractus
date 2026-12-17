import { useCallback, useRef, useState } from "react";
import type { EditKind } from "../memo";

export function useEditSeq(summaryStale: boolean) {
  const [editSeq, setEditSeq] = useState(summaryStale ? 1 : 0);
  const editSeqRef = useRef(summaryStale ? 1 : 0);
  const editKinds = useRef<EditKind[]>(summaryStale ? ["text"] : []);
  const bumpEdit = useCallback((kind: EditKind) => {
    editKinds.current = [...editKinds.current, kind];
    setEditSeq(++editSeqRef.current);
  }, []);
  return { editSeq, editSeqRef, editKinds, bumpEdit };
}
export type EditSeq = ReturnType<typeof useEditSeq>;
