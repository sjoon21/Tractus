// 택트 한마디: 그 순간 앱이 아는 사실(단계·개수)만 말한다 (docs/design/tact.md 3.3).
import { expect, test } from "vitest";
import { START_ASK, type AskSource, type AskState } from "../ask";
import { t } from "../i18n";
import { fillerFor, FILLERS, tactLine } from "./lines";

const st = (p: Partial<AskState>): AskState => ({ ...START_ASK, ...p });
const src = (meeting_id: string): AskSource => ({ meeting_id, title: "노트", date: "2026-11-30", segment_id: "s0001", speaker: null, start: 0, text: "" });

test("노트 안 질문은 찾은 곳을 말하지 않는다", () => {
  expect(tactLine("meeting", st({ phase: "retrieve" }), 42)).toBe(t("대화 {n}개를 읽는 중이에요", { n: 42 }));
  expect(tactLine("meeting", st({ phase: "retrieve", sources: [src("m1")] }), 42)).toBe(t("대화 {n}개를 읽는 중이에요", { n: 42 }));
  expect(tactLine("meeting", st({ phase: "answer", sources: [src("m1"), src("m1")] }), 42)).toBe(t("정리하는 중이에요"));
});
test("전체 질문은 노트 수와 곳 수를 센다", () => {
  expect(tactLine("global", st({ phase: "retrieve" }), 0)).toBe(t("노트를 찾는 중이에요"));
  expect(tactLine("global", st({ phase: "retrieve", sources: [src("a"), src("a"), src("b")] }), 0)).toBe(t("노트 {m}개에서 {k}곳을 찾았어요", { m: 2, k: 3 }));
  expect(tactLine("global", st({ phase: "answer", sources: [src("a"), src("b")] }), 0)).toBe(t("찾은 {k}곳을 바탕으로 정리할게요", { k: 2 }));
});
test("시작·끝·멈춤", () => {
  expect(tactLine("meeting", st({}), 3)).toBe(t("질문을 읽었어요"));
  expect(tactLine("global", st({ phase: "done", citations: [{ meeting_id: "a", segment_id: "s0001", start: 0 }] }), 0)).toBe(t("근거 {n}곳에서 확인했어요", { n: 1 }));
  expect(tactLine("meeting", st({ phase: "cancelled" }), 3)).toBeNull();
  expect(tactLine("meeting", st({ phase: "error" }), 3)).toBeNull();
});
test("근거 없음", () => expect(tactLine("meeting", st({ phase: "done", citations: [] }), 9)).toBe(t("노트에서 근거를 찾지 못했어요")));
test("이름·원문을 넣지 않는다", () => {
  const s = st({ phase: "answer", sources: [{ ...src("a"), speaker: "김지훈", text: "GPU 이야기" }] });
  expect(tactLine("global", s, 0)).not.toMatch(/김지훈|GPU/);
  expect(tactLine("global", { ...s, phase: "retrieve" }, 0)).not.toMatch(/김지훈|GPU/);
});
test("가벼운 한마디에 이모지가 없다", () => FILLERS.forEach((f) => expect(f).not.toMatch(/\p{Extended_Pictographic}/u)));
test("가벼운 한마디는 차례로 돈다", () => {
  expect(fillerFor(0)).toBe(FILLERS[0]);
  expect(fillerFor(FILLERS.length + 1)).toBe(FILLERS[1]);
});
