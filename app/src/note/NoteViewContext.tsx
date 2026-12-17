import { createContext, useContext, type MutableRefObject } from "react";
import type { Notify } from "../App";
import type { AskPhase } from "../ask";
import type { AttachControls } from "../attach";
import type { EditKind } from "../memo";
import type { TactRequest } from "../tact/actions";

export interface NoteView {
  id: string;
  memoNote: boolean;
  recorded: boolean;
  hasSegments: boolean;
  notify: Notify;
  onChanged: () => void;
  summaryRev: number;
  refreshNote: () => void;
  edit: { editSeq: number; editSeqRef: MutableRefObject<number>; editKinds: MutableRefObject<EditKind[]> };
  busy: boolean;
  attach?: AttachControls;
  seekTo: (sec: number, play?: boolean) => void;
  openMemoLine: (segId: string | null) => void;
  starts: Map<string, number>;
  railStarts: Map<string, number>;
  memoLines: Map<string, number>;
  setRunning: { summary: (r: boolean) => void; minutes: (r: boolean) => void; enhance: (r: boolean) => void };
  tactReq: TactRequest | null;
  doneTact: (nonce: number) => void;
  setAskPhase: (p: AskPhase | null) => void;
}

const Ctx = createContext<NoteView | null>(null);
export const NoteViewProvider = Ctx.Provider;

export function useNoteView(): NoteView {
  const v = useContext(Ctx);
  if (!v) throw new Error("useNoteView must be used inside NoteViewProvider");
  return v;
}

export function useTactReq(): Pick<NoteView, "tactReq"> & Partial<Pick<NoteView, "doneTact">> {
  const v = useContext(Ctx);
  return { tactReq: v?.tactReq ?? null, doneTact: v?.doneTact };
}
