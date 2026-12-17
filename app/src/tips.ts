import { useEffect, useState } from "react";
import { t } from "./i18n";

export const TIPS = {
  ask: t("모든 노트에 대해 물어볼 수 있습니다. 답에 붙은 시각을 누르면 그 자리를 엽니다."),
  calendar: t("곧 시작하는 일정입니다. 누르면 일정 제목과 참석자 이름으로 녹음합니다."),
  transcript: t("시각을 누르면 그 자리부터 재생하고, 문장을 누르면 고칠 수 있습니다."),
  speakers: t("참석자 이름을 눌러 정하세요. 목소리를 등록하면 다음 녹음부터 알아봅니다."),
  export: t("Markdown·Word·PDF로 내보내거나 Obsidian 볼트로 보낼 수 있습니다."),
  enhance: t("녹음하며 적은 메모를 뼈대로, 대화 내용에서 찾은 세부를 붙여 노트를 완성합니다."),
} as const;
export type TipId = keyof typeof TIPS;
export const TIP_OK = t("알겠습니다");
export const TIP_OFF = t("안내 끄기");

const KEY = "tractus.tips";
export interface TipState {
  seen: string[];
  off: boolean;
}
const EMPTY: TipState = { seen: [], off: false };

export function readTips(): TipState {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "null") as Partial<TipState> | null;
    return { seen: Array.isArray(v?.seen) ? v.seen.filter((x) => typeof x === "string") : [], off: v?.off === true };
  } catch {
    return EMPTY;
  }
}
function writeTips(s: TipState) {
  try {
    localStorage.setItem(KEY, JSON.stringify(s));
  } catch {
  }
}

export const wants = (s: TipState, id: string) => !s.off && !s.seen.includes(id);

let state: TipState = readTips();
let active: string | null = null;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((f) => f());

export function seeTip(id: string) {
  state = { ...state, seen: [...new Set([...state.seen, id])] };
  writeTips(state);
  if (active === id) active = null;
  emit();
}
export function tipsOff(off = true) {
  state = { ...state, off };
  writeTips(state);
  if (off) active = null;
  emit();
}
export function resetTips() {
  state = EMPTY;
  writeTips(state);
  active = null;
  emit();
}

export function useWanted(id: TipId): boolean {
  const [, tick] = useState(0);
  useEffect(() => {
    const f = () => tick((n) => n + 1);
    listeners.add(f);
    return () => void listeners.delete(f);
  }, []);
  return wants(state, id);
}

export function useTip(id: TipId, ready: boolean): boolean {
  const [n, tick] = useState(0);
  useEffect(() => {
    const f = () => tick((n) => n + 1);
    listeners.add(f);
    return () => void listeners.delete(f);
  }, []);
  const eligible = ready && wants(state, id);
  useEffect(() => {
    if (eligible && active === null) {
      active = id;
      emit();
    }
  }, [eligible, id, n]);
  useEffect(
    () => () => {
      if (active === id) {
        active = null;
        emit();
      }
    },
    [eligible, id],
  );
  return eligible && active === id;
}
