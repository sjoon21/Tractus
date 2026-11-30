// 택트 한마디 (docs/design/tact.md 3.3, WORDS.md §4.33): 그 순간 앱이 아는 사실(단계·개수)만 말한다.
// 사람 이름·노트 원문은 넣지 않는다 (영어 화면에 한국어가 섞이지 않게, 이름 없는 참석자는 코어가 한국어로 준다)
import { t } from "../i18n";
import type { AskState } from "../ask";

/** segments: 노트 안 질문이면 그 노트의 대화 수 (전체 질문은 쓰지 않는다). 멈춤·오류는 null (한마디를 지운다) */
export function tactLine(scope: "meeting" | "global", s: AskState, segments: number): string | null {
  const k = s.sources.length;
  switch (s.phase) {
    case "starting":
      return t("질문을 읽었어요");
    case "retrieve":
      if (scope === "meeting") return t("대화 {n}개를 읽는 중이에요", { n: segments });
      return k ? t("노트 {m}개에서 {k}곳을 찾았어요", { m: new Set(s.sources.map((x) => x.meeting_id)).size, k }) : t("노트를 찾는 중이에요");
    case "answer":
      return scope === "global" ? t("찾은 {k}곳을 바탕으로 정리할게요", { k }) : t("정리하는 중이에요");
    case "done":
      return s.citations.length ? t("근거 {n}곳에서 확인했어요", { n: s.citations.length }) : t("노트에서 근거를 찾지 못했어요");
    default:
      return null;
  }
}

/** 가벼운 한마디: 한 단계가 FILLER_AFTER_MS를 넘게 이어질 때만 섞는다. 이모지 없음 */
export const FILLERS: string[] = [t("질문이 꽤 넓네요, 조금만 더 볼게요"), t("거의 다 왔어요"), t("꼼꼼히 읽는 중이에요"), t("조금만 기다려 주세요")];
export const fillerFor = (seq: number): string => FILLERS[seq % FILLERS.length];
export const FILLER_AFTER_MS = 4000;
