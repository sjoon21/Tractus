import type { Decision } from "./caps";
import { t } from "./i18n";
import { fmtTime } from "./lib";

export type AfterRecord = "ask" | "convert" | "later";

export const afterRecord = (v: unknown): AfterRecord => (v === "convert" || v === "later" ? v : "ask");

export type StopAction =
  | { kind: "convert" }
  | { kind: "later" }
  | { kind: "ask" }
  | { kind: "leave" };

export function stopAction(o: { setting: AfterRecord; convertOk: boolean; attach: boolean }): StopAction {
  if (o.attach || o.setting === "convert") return o.convertOk ? { kind: "convert" } : { kind: "leave" };
  return { kind: o.setting === "later" ? "later" : "ask" };
}

export type AskChoice = "convert" | "later";

export interface AskView {
  convertEnabled: boolean;
  reason: string | null;
  focus: AskChoice;
}

export function askView(convert: Decision): AskView {
  return convert.ok ? { convertEnabled: true, reason: null, focus: "convert" } : { convertEnabled: false, reason: convert.reason, focus: "later" };
}

export const rememberedChoice = (choice: AskChoice, remember: boolean): AfterRecord | null => (remember ? choice : null);

export const effectiveChoice = (choice: AskChoice, convertOk: boolean): AskChoice => (choice === "convert" && !convertOk ? "later" : choice);

export const ASK_BLOCKS_RECORD = t("방금 한 녹음을 어떻게 할지 먼저 정해 주세요");

export const AFTER_ASK = {
  title: t("녹음을 끝냈습니다"),
  body: (seconds: number) => t("녹음 길이 {time}. 나중에 변환해도 노트로 저장되어 바로 들어 볼 수 있습니다.", { time: fmtTime(seconds) }),
  convert: t("바로 변환하기"),
  later: t("나중에 변환하기"),
  pending: t("녹음을 끝냈습니다. 지금 변환할지 정해 주세요."),
  remember: t("다음부터 묻지 않기"),
  rememberHint: t("고른 방법이 설정의 ‘녹음을 끝내면’에 저장됩니다."),
} as const;

export const AFTER_SETTING = {
  label: t("녹음을 끝내면"),
  options: [
    { value: "ask", label: t("매번 묻기") },
    { value: "convert", label: t("바로 변환하기") },
    { value: "later", label: t("저장만 하고 나중에 변환하기") },
  ] as { value: AfterRecord; label: string }[],
} as const;
