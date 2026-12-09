// 택트 메뉴의 동작과 패널로 가는 지름길 (docs/design/tact.md 3.2). 메뉴는 패널을 열고, 패널이 자기 선택(요약 유형·AI 공급자)으로 시작한다.
import type { AskPhase } from "../ask";
import { t } from "../i18n";
import { POLISH_AGAIN_TITLE, POLISH_LABEL, polishRunning } from "../polish";
import { CONVERT_FIRST } from "../recorded";
import type { BotState } from "./types";

export type TactAction = "ask" | "polish" | "summary" | "minutes" | "enhance";

/** 메뉴가 패널에 남기는 요청. nonce가 오를 때마다 새 요청이다 (내보내기의 ExportReq와 같다) */
export interface TactRequest {
  action: "ask" | "summary" | "minutes" | "enhance";
  nonce: number;
  question?: string;
}

/**
 * 패널이 요청을 어떻게 할지: 자기 요청이 아니거나 이미 처리했으면 none, 아직 읽는 중이면 wait,
 * 결과가 있으면 다시 만들지 않고 open(열기만), 그 밖에는 run.
 */
export function requestToRun(req: TactRequest | null, action: TactRequest["action"], handled: number, ready: boolean, hasResult: boolean): "none" | "wait" | "run" | "open" {
  if (!req || req.action !== action || req.nonce <= handled) return "none";
  if (!ready) return "wait";
  return hasResult ? "open" : "run";
}

export interface TactMenuAction {
  id: Exclude<TactAction, "ask">;
  label: string;
  hint: string;
  /** 못 하는 이유 (메뉴 줄을 잠근다). 없으면 할 수 있다 */
  blocked: string | null;
  /** 항목 아래 작은 보조 표시 (예: 스마트 교정에 쓰이는 AI 공급자) */
  meta?: string | null;
}

/**
 * 메뉴의 동작 줄 (spec 3.2, 6절 6번). 메모 노트는 요약만, 녹음 노트는 교정·요약·회의록·노트 완성 순서다.  // words-ok: 회의록은 문서 이름
 * 변환 전 노트는 모두 잠그고, 대화가 없으면 교정을 잠근다. 나머지 잠금 이유(*Off)는 각 패널이 시작을 거절하는 조건과 같다(MeetingView가 만든다).
 * polishAgain: 남은 교정 제안이 있어 다시 교정하면 그 제안이 새 제안으로 바뀐다(설명 줄에 알린다)
 */
export function tactActions(n: {
  memoNote: boolean;
  recorded: boolean;
  hasSegments: boolean;
  polishOff: string | null;
  polishAgain: boolean;
  polishProvider?: string | null;
  summaryOff: string | null;
  minutesOff: string | null;
  enhanceOff: string | null;
}): TactMenuAction[] {
  const why = (own: string | null) => (n.recorded ? CONVERT_FIRST : own);
  const summary: TactMenuAction = { id: "summary", label: t("요약 만들기"), hint: t("핵심·할 일을 근거와 함께"), blocked: why(n.summaryOff) };
  if (n.memoNote) return [summary];
  return [
    { id: "polish", label: POLISH_LABEL, hint: n.polishAgain ? POLISH_AGAIN_TITLE : t("잘못 알아들은 말을 고치자고 제안해요"), blocked: why(n.hasSegments ? n.polishOff : t("대화 내용이 없습니다")), meta: n.polishProvider ?? null },
    summary,
    { id: "minutes", label: t("회의록 만들기"), hint: t("결정·담당·기한 칸 채우기"), blocked: why(n.minutesOff) }, // words-ok: 회의록은 문서 이름
    { id: "enhance", label: t("노트 완성"), hint: t("내 메모를 뼈대로 정리"), blocked: why(n.enhanceOff) },
  ];
}

export type TactJob = "polish" | "summary" | "minutes" | "enhance" | "ask";

/** 도는 작업의 순서: 켜지면 끝에 붙이고(이미 있으면 끝으로), 꺼지면 뺀다 */
export function pushRunning(order: TactJob[], job: TactJob, running: boolean): TactJob[] {
  const rest = order.filter((j) => j !== job);
  return running ? [...rest, job] : rest;
}

/** Dock 택트 단추의 이름: 일하는 동안은 진행 글도 말한다 (세로 Dock은 글을 숨겨 이름만 남는다) */
export const tactName = (busyText: string | null) => (busyText ? t("택트 · {busy}", { busy: busyText }) : t("택트"));

const ASK_FACE: Partial<Record<AskPhase, BotState>> = { starting: "thinking", retrieve: "retrieve", answer: "writing" };

/** Dock 택트 단추의 얼굴과 글: 가장 나중에 시작한 작업 (6절 10번). 개수가 있는 교정만 진행을 글로 보인다 */
export function tactBusy(order: TactJob[], s: { polish: { done: number; total: number }; ask: AskPhase | null }): { state: BotState; text: string | null } {
  switch (order.at(-1)) {
    case undefined:
      return { state: "idle", text: null };
    case "ask":
      return { state: (s.ask && ASK_FACE[s.ask]) ?? "thinking", text: t("답하는 중") };
    case "polish":
      return { state: "writing", text: polishRunning(s.polish.done, s.polish.total) };
    case "summary":
      return { state: "writing", text: t("요약 쓰는 중") };
    case "minutes":
      return { state: "writing", text: t("회의록 쓰는 중") }; // words-ok: 회의록은 문서 이름
    case "enhance":
      return { state: "writing", text: t("노트 완성 중") };
  }
}
