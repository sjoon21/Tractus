import type { MeetingInfo, PendingRecording } from "./api";
import type { Decision } from "./caps";
import { isMemo } from "./memo";
import { t } from "./i18n";
import { baseName } from "./lib";

export interface AttachTarget {
  id: string;
  title: string;
}

export type AttachPhase = "idle" | "recording" | "converting";

export interface AttachState {
  phase: AttachPhase;
  target: AttachTarget | null;
}

export const IDLE_ATTACH: AttachState = { phase: "idle", target: null };

export type AttachAction =
  | { type: "record"; target: AttachTarget }
  | { type: "convert"; target: AttachTarget }
  | { type: "abort" }
  | { type: "finish" };

export function attachReduce(s: AttachState, a: AttachAction): AttachState {
  switch (a.type) {
    case "record":
      return s.phase === "idle" ? { phase: "recording", target: a.target } : s;
    case "convert":
      return s.phase === "converting" ? s : { phase: "converting", target: s.phase === "recording" && s.target ? s.target : a.target };
    case "abort":
    case "finish":
      return IDLE_ATTACH;
  }
}

export const lockOf = (s: AttachState, id: string): "recording" | "converting" | null => (s.target?.id === id && s.phase !== "idle" ? s.phase : null);

export function resolveTarget(id: string | null | undefined, notes: MeetingInfo[]): AttachTarget | null {
  const n = id ? notes.find((m) => m.id === id) : undefined;
  return n && isMemo(n) ? { id: n.id, title: n.title } : null;
}

export const pendingTarget = (p: PendingRecording, notes: MeetingInfo[]): AttachTarget | null => resolveTarget(p.attach_to, notes);

export interface AttachControls {
  lock: "recording" | "converting" | null;
  blocked: string | null;
  convert?: Decision;
  onRecord: (t: AttachTarget) => void;
  onFile: (t: AttachTarget) => void;
}

const titleOf = (title: string) => title || t("제목 없음");

export const RECORD_LABEL = (title: string) => t("‘{title}’ 노트에 녹음 추가 중", { title: titleOf(title) });
export const PENDING_LABEL = (title: string) => t("‘{title}’ 노트에 추가할 녹음", { title: titleOf(title) });
export const DROP_LABEL = (title: string) => t("파일을 놓으면 ‘{title}’ 노트에 추가합니다", { title: titleOf(title) });
export const DROP_CONFIRM = {
  title: (title: string) => t("‘{title}’ 노트에 파일을 추가할까요?", { title: titleOf(title) }),
  body: t("추가하면 지금까지 쓴 글은 메모 탭으로 옮겨지고, 노트는 녹음 노트로 바뀝니다. 되돌릴 수 없습니다."),
  cancel: t("취소"),
  confirm: t("추가"),
} as const;
export const ADD_RECORDING = t("녹음 추가");
export const ADD_FILE = t("파일에서 추가");
export const ADD_TITLE = t("이 노트에 녹음을 추가합니다. 지금까지 쓴 글은 메모 탭으로 옮겨집니다");
export const ADD_FILE_TITLE = t("오디오·동영상 파일을 이 노트에 추가합니다. 지금까지 쓴 글은 메모 탭으로 옮겨집니다");
export const ADD_BADGE = t("추가하기");
export const BUSY_RECORDING = t("이미 녹음 중입니다");
export const BUSY_CONVERTING = t("변환이 끝난 뒤에 녹음할 수 있습니다");
export const BUSY_JOB = t("작업이 끝난 뒤에 추가할 수 있습니다");
export const IMPORT_BUSY = t("다른 변환이 끝난 뒤에 추가할 수 있습니다");
export const LOCK_NOTICE = { recording: t("녹음이 끝나면 다시 쓸 수 있습니다"), converting: t("변환이 끝나면 다시 쓸 수 있습니다") } as const;
export const ADDED = (title: string, file: string) => t("‘{title}’ 노트에 녹음을 추가했습니다 — {file}", { title: titleOf(title), file });
export const failedFile = (file: string, why: string) => t("‘{file}’을(를) 텍스트로 변환하지 못했습니다{why}", { file: baseName(file), why });

export function addBlocked(o: { recording: boolean; transcribing: boolean; lock: "recording" | "converting" | null; busy?: boolean }): string | null {
  if (o.lock) return LOCK_NOTICE[o.lock];
  if (o.recording) return BUSY_RECORDING;
  if (o.transcribing) return BUSY_CONVERTING;
  return o.busy ? BUSY_JOB : null;
}
