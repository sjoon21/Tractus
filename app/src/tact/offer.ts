// 택트가 먼저 말 걸기 (docs/design/tact.md 3.4, 6절 7·8번): 변환이 막 끝난 노트에서 이 기기가 이미 아는 사실(개수)만 말하고, AI 일은 제안만 한다.
// 노트 내용은 사용자가 단추를 눌러야 AI 공급자로 나간다. 같은 노트에 같은 제안은 한 번 (hintDismiss.ts에 기록).
import { t } from "../i18n";

export type OfferKind = "summary" | "enhance";

export interface OfferInput {
  justConverted: boolean;
  /** 설정의 `택트가 먼저 말 걸기` (tact/prefs.readTalk) */
  talk: boolean;
  recording: boolean;
  /** 등록된 AI 공급자가 있다: 없으면 제안하지 않는다(키를 넣으라고 조르지 않는다) */
  hasProvider: boolean;
  segments: number;
  speakers: number;
  /** 녹음 중 메모 개수 */
  memos: number;
  /** 이 노트에 이 제안을 이미 했는가 */
  offered: (kind: OfferKind) => boolean;
}

export const INTRO = t("안녕하세요, 택트예요. 이 노트에 대해 묻거나 요약을 맡겨 주세요.");

/** 녹음 중 메모 개수: 북마크(kind "bookmark")는 세지 않는다 */
export const recordingMemos = (marks: { kind: string }[]) => marks.filter((m) => m.kind === "memo").length;

export const offerKey = (kind: OfferKind, noteId: string) => `tractus.hint.tact.${kind}.${noteId}`;

export function tactOffer(i: OfferInput): { kind: OfferKind; text: string; action: string } | null {
  if (!i.justConverted || !i.talk || i.recording || !i.hasProvider || i.segments === 0) return null;
  if (i.memos > 0 && !i.offered("enhance")) return { kind: "enhance", text: t("녹음 중 메모가 {n}개 있네요. 노트 완성으로 정리해 볼까요?", { n: i.memos }), action: t("노트 완성") };
  if (i.offered("summary")) return null;
  const text = i.speakers > 0 ? t("변환 끝났어요. 대화 {n}개, 참석자 {m}명이에요. 요약해 둘까요?", { n: i.segments, m: i.speakers }) : t("변환 끝났어요. 대화 {n}개예요. 요약해 둘까요?", { n: i.segments });
  return { kind: "summary", text, action: t("요약 만들기") };
}
