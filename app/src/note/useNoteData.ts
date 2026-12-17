import { useCallback, useMemo, useReducer, useRef } from "react";
import type { MeetingDetail } from "../api";
import type { TextEdit } from "../lib";
import { INITIAL_NOTE, noteReduce, viewNote } from "./noteState";

export function useNoteData() {
  const [state, dispatch] = useReducer(noteReduce, INITIAL_NOTE);
  const confirmed = useRef<MeetingDetail | null>(null);
  const detail = useMemo(() => viewNote(state), [state]);
  const commit = useCallback((d: MeetingDetail) => {
    confirmed.current = d;
    dispatch({ type: "commit", detail: d });
  }, []);
  const patchView = useCallback((fn: (d: MeetingDetail) => MeetingDetail) => dispatch({ type: "patch", fn }), []);
  const patchConfirmed = useCallback((fn: (d: MeetingDetail) => MeetingDetail) => {
    if (confirmed.current) confirmed.current = fn(confirmed.current);
  }, []);
  const pend = useCallback((edits: TextEdit[]) => dispatch({ type: "pend", edits }), []);
  const settle = useCallback((edits: TextEdit[]) => dispatch({ type: "settle", edits }), []);
  const refresh = useCallback(() => dispatch({ type: "refresh" }), []);
  return { detail, summaryRev: state.rev, confirmed, commit, patchView, patchConfirmed, pend, settle, refresh };
}
export type NoteData = ReturnType<typeof useNoteData>;
