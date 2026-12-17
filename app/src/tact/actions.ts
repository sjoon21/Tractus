import type { AskPhase } from "../ask";
import { t } from "../i18n";
import { POLISH_AGAIN_TITLE, POLISH_LABEL, polishRunning } from "../polish";
import { CONVERT_FIRST } from "../recorded";
import type { BotState } from "./types";

export type TactAction = "ask" | "polish" | "summary" | "minutes" | "enhance";

export interface TactRequest {
  action: "ask" | "summary" | "minutes" | "enhance";
  nonce: number;
  question?: string;
}

export function requestToRun(req: TactRequest | null, action: TactRequest["action"], handled: number, ready: boolean, hasResult: boolean): "none" | "wait" | "run" | "open" {
  if (!req || req.action !== action || req.nonce <= handled) return "none";
  if (!ready) return "wait";
  return hasResult ? "open" : "run";
}

export interface TactMenuAction {
  id: Exclude<TactAction, "ask">;
  label: string;
  hint: string;
  blocked: string | null;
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

export function pushRunning(order: TactJob[], job: TactJob, running: boolean): TactJob[] {
  const rest = order.filter((j) => j !== job);
  return running ? [...rest, job] : rest;
}

export const tactName = (busyText: string | null) => (busyText ? t("택트 · {busy}", { busy: busyText }) : t("택트"));

const ASK_FACE: Partial<Record<AskPhase, BotState>> = { starting: "thinking", retrieve: "retrieve", answer: "writing" };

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
