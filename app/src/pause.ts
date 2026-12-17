import { t } from "./i18n";
import { fmtTime, type RecPhase } from "./lib";

export const PAUSE_LABEL = t("일시정지");
export const RESUME_LABEL = t("계속");
export const PAUSE_TITLE = t("소리 받기를 잠시 멈춥니다. 멈춘 시간은 녹음에 들어가지 않습니다");
export const RESUME_TITLE = t("녹음을 이어서 합니다. 마이크 사용 표시는 녹음을 끝낼 때까지 켜져 있습니다");
export const MUTE_LABEL = t("마이크 끄기");
export const UNMUTE_LABEL = t("마이크 켜기");
export const MUTE_TITLE = t("녹음은 계속되고 내 마이크 소리만 빠집니다");
export const MUTED_STATUS = t("마이크 꺼짐");
export const PAUSED_STATUS = (seconds: number) => t("일시정지됨 {time}", { time: fmtTime(seconds) });

export interface RecButton {
  text: string;
  time: string | null;
  live: boolean;
}

export function recButton(o: { phase: RecPhase; t: number; saving: boolean; converting: boolean; waiting: boolean; asking?: boolean }): RecButton {
  if (o.phase === "paused") return { text: t("일시정지됨"), time: fmtTime(o.t), live: false };
  if (o.phase === "recording" || o.phase === "starting" || o.phase === "stopping") return { text: t("녹음 중"), time: fmtTime(o.t), live: true };
  if (o.asking) return { text: t("녹음 끝남"), time: null, live: false };
  if (o.saving) return { text: t("저장 중…"), time: null, live: false };
  if (o.converting) return { text: t("변환 중…"), time: null, live: false };
  if (o.waiting) return { text: t("변환 대기 중…"), time: null, live: false };
  return { text: t("녹음"), time: null, live: false };
}

export interface ClockAnchor {
  t: number;
  at: number;
}

export const clockAt = (a: ClockAnchor, nowMs: number): number => a.t + Math.max(0, nowMs - a.at) / 1000;

export const resumedStartMs = (nowMs: number, elapsedSec: number): number => nowMs - Math.round(elapsedSec * 1000);
