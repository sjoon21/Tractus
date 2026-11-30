// 택트가 먼저 말 걸기: 이 기기에서 이미 아는 사실(개수)만 말하고 AI 일은 제안만 한다 (docs/design/tact.md 3.4, 6절 7번).
import { expect, test } from "vitest";
import { t } from "../i18n";
import { offerKey, recordingMemos, tactOffer, type OfferInput } from "./offer";

const base: OfferInput = { justConverted: true, talk: true, recording: false, hasProvider: true, segments: 42, speakers: 3, memos: 0, offered: () => false };

test("요약 제안은 아는 사실만 말한다", () => expect(tactOffer(base)?.text).toBe(t("변환 끝났어요. 대화 {n}개, 참석자 {m}명이에요. 요약해 둘까요?", { n: 42, m: 3 })));
test("메모가 있으면 노트 완성을 먼저", () => expect(tactOffer({ ...base, memos: 5 })?.kind).toBe("enhance"));
test("노트 완성을 이미 제안했으면 요약을", () => expect(tactOffer({ ...base, memos: 5, offered: (k) => k === "enhance" })?.kind).toBe("summary"));
test("녹음 중·공급자 없음·끔·이미 제안함·방금 변환 아님·대화 없음이면 말하지 않는다", () => {
  for (const o of [{ recording: true }, { hasProvider: false }, { talk: false }, { offered: () => true }, { justConverted: false }, { segments: 0 }]) expect(tactOffer({ ...base, ...o })).toBeNull();
});
test("참석자를 모르면 대화 수만", () => expect(tactOffer({ ...base, speakers: 0 })?.text).toBe(t("변환 끝났어요. 대화 {n}개예요. 요약해 둘까요?", { n: 42 })));
test("제안 기록은 노트마다", () => expect(offerKey("summary", "n1")).toBe("tractus.hint.tact.summary.n1"));
test("녹음 중 메모만 센다: 북마크는 빼고", () => expect(recordingMemos([{ kind: "memo" }, { kind: "bookmark" }, { kind: "memo" }])).toBe(2));
