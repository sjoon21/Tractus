import { useEffect, useState } from "react";
import type { MeetingInfo } from "./api";
import { ONBOARD_MODELS } from "./caps";
import { t } from "./i18n";

export const ONBOARD_TITLE = t("Tractus 시작하기");
export const ONBOARD_CLOSE = t("닫기");
export const SAMPLE_BADGE = t("예시");
export const HELP_SECTION = t("도움말");
export const HELP_REPLAY = t("처음 사용 안내");
export const HELP_REPLAY_BUTTON = t("다시 보기");
export const HELP_TIPS = t("기능 안내");

export type StepId = "models" | "sample" | "record" | "enhance";
export interface Step {
  id: StepId;
  label: string;
  hint: string;
  action: string;
  done: boolean;
}

const KEY = "tractus.onboarding";
export interface OnboardState {
  dismissed: boolean;
  sampleOpened: boolean;
  enhancedSeen: boolean;
  tactIntro: boolean;
}
const EMPTY: OnboardState = { dismissed: false, sampleOpened: false, enhancedSeen: false, tactIntro: false };
const EVENT = "tractus-onboarding";

export function readOnboard(): OnboardState {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "null") as Partial<OnboardState> | null;
    return { dismissed: v?.dismissed === true, sampleOpened: v?.sampleOpened === true, enhancedSeen: v?.enhancedSeen === true, tactIntro: v?.tactIntro === true };
  } catch {
    return EMPTY;
  }
}

export function markOnboard(key: keyof OnboardState, value = true) {
  const cur = readOnboard();
  if (cur[key] === value) return;
  try {
    localStorage.setItem(KEY, JSON.stringify({ ...cur, [key]: value }));
  } catch {
  }
  window.dispatchEvent(new Event(EVENT));
}

export function resetOnboard() {
  try {
    localStorage.removeItem(KEY);
  } catch {
  }
  window.dispatchEvent(new Event(EVENT));
}

export function useOnboard(): OnboardState {
  const [s, set] = useState(readOnboard);
  useEffect(() => {
    const f = () => set(readOnboard());
    window.addEventListener(EVENT, f);
    return () => window.removeEventListener(EVENT, f);
  }, []);
  return s;
}

export function onboardSteps(s: OnboardState, notes: MeetingInfo[], convertOk: boolean): Step[] {
  const recorded = notes.some((n) => n.kind !== "memo" && !n.sample);
  return [
    { id: "models", ...ONBOARD_MODELS, done: convertOk },
    { id: "sample", label: t("예시 노트 둘러보기"), hint: t("녹음 없이 대화 내용·요약·완성된 노트를 미리 봅니다."), action: t("예시 노트 열기"), done: s.sampleOpened },
    { id: "record", label: t("첫 녹음"), hint: t("녹음하며 짧게 메모해 두세요. 끝나면 이 Mac에서 텍스트로 바꿉니다."), action: t("녹음 시작"), done: recorded },
    { id: "enhance", label: t("완성된 노트 보기"), hint: t("메모 탭에서 내 메모에 대화 내용의 세부가 붙은 노트를 봅니다."), action: t("예시 노트에서 보기"), done: s.enhancedSeen },
  ];
}

export const showOnboard = (s: OnboardState, steps: Step[]) => !s.dismissed && steps.some((x) => !x.done);
