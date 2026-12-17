import type { MeetingDetail } from "../api";
import { applyEdits, type TextEdit } from "../lib";

export interface NoteState {
  base: MeetingDetail | null;
  pending: TextEdit[][];
  rev: number;
}

export const INITIAL_NOTE: NoteState = { base: null, pending: [], rev: 0 };

export type NoteAction =
  | { type: "commit"; detail: MeetingDetail }
  | { type: "patch"; fn: (d: MeetingDetail) => MeetingDetail }
  | { type: "pend"; edits: TextEdit[] }
  | { type: "settle"; edits: TextEdit[] }
  | { type: "refresh" };

export function noteReduce(s: NoteState, a: NoteAction): NoteState {
  switch (a.type) {
    case "commit":
      return { ...s, base: a.detail, rev: s.rev + 1 };
    case "patch":
      return s.base ? { ...s, base: a.fn(s.base) } : s;
    case "pend":
      return { ...s, pending: [...s.pending, a.edits] };
    case "settle":
      return { ...s, pending: s.pending.filter((x) => x !== a.edits) };
    case "refresh":
      return { ...s, rev: s.rev + 1 };
  }
}

export function viewNote(s: NoteState): MeetingDetail | null {
  return s.base && s.pending.length ? { ...s.base, segments: s.pending.reduce(applyEdits, s.base.segments) } : s.base;
}
