// 홈 자리의 큰 택트 (docs/design/tact.md "홈 자리", WORDS.md §4.35): 이 기기가 아는 사실(시각·개수·진행)만 말한다
import { t } from "../i18n";
import { weekStart, ymd } from "../week";

/** 시간대 인사 (이 Mac의 시각) */
export function greeting(hour: number): string {
  if (hour >= 5 && hour < 12) return t("좋은 아침이에요");
  if (hour >= 12 && hour < 18) return t("좋은 오후예요");
  if (hour >= 18 && hour < 23) return t("좋은 저녁이에요");
  return t("안녕하세요");
}

/** 인사 아래 사실 한 줄: 이번 주 노트(만든 날, 이번 주 띠와 같은 셈)·오늘 일정(띠가 이미 읽은 것). 0개는 말하지 않는다 */
export function homeFacts(notes: readonly { created_at: string; sample?: boolean }[], now: Date, eventsToday: number | null): string {
  const from = ymd(weekStart(now));
  const week = notes.filter((n) => !n.sample && n.created_at.slice(0, 10) >= from).length;
  return [week > 0 && t("이번 주 노트 {n}개", { n: week }), eventsToday && t("오늘 일정 {n}개", { n: eventsToday })].filter(Boolean).join(" · ");
}

export type HomeWork = { count: number; step: { n: number; total: number } | null };

/** 뒤에서 도는 텍스트 변환(녹음 변환 줄 + 변환 전 노트 줄). 변환 전 노트만 여러 개 돌 때는 n/total을 붙인다 */
export function homeWork(o: { transcribing: boolean; waiting: number; converting: boolean; convProgress: { n: number; total: number } | null }): HomeWork | null {
  const tx = (o.transcribing ? 1 : 0) + o.waiting;
  if (!tx && o.convProgress && o.converting) return { count: o.convProgress.total, step: o.convProgress };
  const count = tx + (o.converting ? (o.convProgress ? o.convProgress.total - o.convProgress.n + 1 : 1) : 0);
  return count ? { count, step: null } : null;
}

export const workLine = (w: HomeWork): string =>
  t("녹음 {n}개를 텍스트로 변환하는 중", { n: w.count }) + (w.step ? ` · ${w.step.n}/${w.step.total}` : "");

export const HOME_DONE = t("변환 끝났어요. 열어 볼까요?");
export const HOME_ASK = t("노트 전체에 물어보세요");
