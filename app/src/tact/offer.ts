import { t } from "../i18n";

export type OfferKind = "summary" | "enhance";

export interface OfferInput {
  justConverted: boolean;
  talk: boolean;
  recording: boolean;
  hasProvider: boolean;
  segments: number;
  speakers: number;
  memos: number;
  offered: (kind: OfferKind) => boolean;
}

export const INTRO = t("안녕하세요, 택트예요. 이 노트에 대해 묻거나 요약을 맡겨 주세요.");

export const recordingMemos = (marks: { kind: string }[]) => marks.filter((m) => m.kind === "memo").length;

export const offerKey = (kind: OfferKind, noteId: string) => `tractus.hint.tact.${kind}.${noteId}`;

export function tactOffer(i: OfferInput): { kind: OfferKind; text: string; action: string } | null {
  if (!i.justConverted || !i.talk || i.recording || !i.hasProvider || i.segments === 0) return null;
  if (i.memos > 0 && !i.offered("enhance")) return { kind: "enhance", text: t("녹음 중 메모가 {n}개 있네요. 노트 완성으로 정리해 볼까요?", { n: i.memos }), action: t("노트 완성") };
  if (i.offered("summary")) return null;
  const text = i.speakers > 0 ? t("변환 끝났어요. 대화 {n}개, 참석자 {m}명이에요. 요약해 둘까요?", { n: i.segments, m: i.speakers }) : t("변환 끝났어요. 대화 {n}개예요. 요약해 둘까요?", { n: i.segments });
  return { kind: "summary", text, action: t("요약 만들기") };
}
