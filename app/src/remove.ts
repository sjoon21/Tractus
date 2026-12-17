import { t } from "./i18n";
import { isWindows } from "./platform";

export type DeleteTarget =
  | { kind: "note"; id: string; title: string; dir: string; memo?: boolean; withMemo?: boolean }
  | { kind: "recording"; dir: string; startedAt: string };

export interface DeleteState {
  target: DeleteTarget | null;
  busy: boolean;
}

export const IDLE_DELETE: DeleteState = { target: null, busy: false };

export type DeleteAction = { type: "ask"; target: DeleteTarget } | { type: "cancel" } | { type: "start" } | { type: "finish" };

export function deleteReduce(s: DeleteState, a: DeleteAction): DeleteState {
  switch (a.type) {
    case "ask":
      return s.busy ? s : { target: a.target, busy: false };
    case "cancel":
      return s.busy ? s : IDLE_DELETE;
    case "start":
      return s.target && !s.busy ? { ...s, busy: true } : s;
    case "finish":
      return IDLE_DELETE;
  }
}

export const EDIT_BLOCKED = t("노트를 삭제하는 중이라 지금은 수정할 수 없습니다");

export const NOTE_GONE = t("삭제된 노트입니다");

export const recordingLabel = (startedAt: string): string => t("녹음 {date} {time}", { date: startedAt.slice(0, 10), time: startedAt.slice(11, 16) });

export const noteTitle = (title: string): string => title.trim() || t("제목 없음");

const lastPart = (path: string): string => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
const parentPath = (path: string): string => path.replace(/[\\/]+$/, "").replace(/[\\/][^\\/]*$/, "") || "/";

export interface DeleteDialogText {
  title: string;
  body: string;
  warning: string | null;
  cancel: string;
  confirm: string;
  busy: string;
}

export function deleteDialogText(target: DeleteTarget, windows = isWindows()): DeleteDialogText {
  const restore = windows
    ? t("되돌리려면 휴지통에서 ‘{folder}’ 폴더를 복원하세요.", { folder: lastPart(target.dir) })
    : t("되돌리려면 휴지통에서 ‘{folder}’ 폴더를 꺼내 {parent} 폴더에 다시 넣으세요.", { folder: lastPart(target.dir), parent: parentPath(target.dir) });
  const common = { cancel: t("취소"), confirm: t("휴지통으로 이동"), busy: t("옮기는 중…") };
  if (target.kind === "note") {
    return {
      ...common,
      title: t("‘{title}’ 노트를 삭제할까요?", { title: noteTitle(target.title) }),
      warning: target.memo
        ? t("메모 내용과 요약, 질문 기록도 모두 함께 삭제됩니다.")
        : t("이 노트에 적은 메모, 녹음 중 메모, 참석자 이름, 요약·회의록·완성된 노트, 질문 기록도 모두 함께 삭제됩니다."), // words-ok: 회의록은 문서 이름(§4.26)
      body: target.memo
        ? t("메모 내용, 요약, 질문 기록이 휴지통으로 옮겨지고, 검색과 택트에게 하는 질문에서도 빠집니다. {restore}", { restore })
        : target.withMemo
          ? t("녹음 파일, 대화 내용, 메모, 요약, 질문 기록이 휴지통으로 옮겨지고, 검색과 택트에게 하는 질문에서도 빠집니다. {restore}", { restore })
          : t("녹음 파일, 대화 내용, 요약, 질문 기록이 휴지통으로 옮겨지고, 검색과 택트에게 하는 질문에서도 빠집니다. {restore}", { restore }),
    };
  }
  return {
    ...common,
    warning: null,
    title: t("변환 대기 중인 녹음을 삭제할까요?"),
    body: t("{label}에 시작한 녹음입니다. 아직 텍스트로 변환하지 않았습니다. 녹음 파일이 휴지통으로 옮겨집니다. {restore}", { label: recordingLabel(target.startedAt), restore }),
  };
}

export const deletedText = (target: DeleteTarget): string => (target.kind === "note" ? t("‘{title}’ 노트를 휴지통으로 옮겼습니다", { title: noteTitle(target.title) }) : t("녹음을 휴지통으로 옮겼습니다"));

export function deleteFailure(target: DeleteTarget, message: string): { text: string; detail: string | null } {
  const [reason, ...rest] = message.split("\n");
  const base = target.kind === "note" ? t("‘{title}’ 노트를 삭제하지 못했습니다", { title: noteTitle(target.title) }) : t("녹음을 삭제하지 못했습니다");
  return { text: reason ? `${base}. ${reason}` : base, detail: rest.join("\n") || null };
}
