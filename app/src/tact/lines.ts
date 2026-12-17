import { t } from "../i18n";
import type { AskState } from "../ask";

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

export const FILLERS: string[] = [t("질문이 꽤 넓네요, 조금만 더 볼게요"), t("거의 다 왔어요"), t("꼼꼼히 읽는 중이에요"), t("조금만 기다려 주세요")];
export const fillerFor = (seq: number): string => FILLERS[seq % FILLERS.length];
export const FILLER_AFTER_MS = 4000;
