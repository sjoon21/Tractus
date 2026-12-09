// 택트 메뉴의 지름길: 패널이 요청을 한 번만, 준비된 뒤에 처리한다.
import { expect, test } from "vitest";
import { t } from "../i18n";
import { POLISH_AGAIN_TITLE, polishRunning } from "../polish";
import { CONVERT_FIRST } from "../recorded";
import { pushRunning, requestToRun, tactActions, tactBusy, tactName, type TactRequest } from "./actions";

const req = (nonce: number, action: TactRequest["action"] = "summary"): TactRequest => ({ action, nonce });
test("한 번만 실행한다", () => {
  expect(requestToRun(req(1), "summary", 0, true, false)).toBe("run");
  expect(requestToRun(req(1), "summary", 1, true, false)).toBe("none");
});
test("마운트 전·읽기 전에는 기다린다", () => expect(requestToRun(req(2), "summary", 1, false, false)).toBe("wait"));
test("다른 동작의 요청은 무시한다", () => expect(requestToRun(req(3), "minutes", 2, true, true)).toBe("none"));
test("결과가 있으면 다시 만들지 않는다", () => expect(requestToRun(req(3, "minutes"), "minutes", 2, true, true)).toBe("open"));
test("요청이 없으면 아무것도 하지 않는다", () => expect(requestToRun(null, "ask", 0, true, false)).toBe("none"));

const note = { memoNote: false, recorded: false, hasSegments: true, polishOff: null, polishAgain: false, summaryOff: null, minutesOff: null, enhanceOff: null };
test("메모 노트에는 요약만", () => expect(tactActions({ ...note, memoNote: true }).map((a) => a.id)).toEqual(["summary"]));
test("녹음 노트는 교정·요약·회의록·노트 완성 순서", () => expect(tactActions(note).map((a) => a.id)).toEqual(["polish", "summary", "minutes", "enhance"])); // words-ok: 회의록은 문서 이름
test("변환 전 노트는 모두 잠긴다", () => expect(tactActions({ ...note, recorded: true, hasSegments: false }).every((a) => a.blocked === CONVERT_FIRST)).toBe(true));
test("대화가 없으면 교정만 잠기고, 넘겨받은 이유는 그 줄에 붙는다", () => {
  expect(tactActions({ ...note, hasSegments: false }).map((a) => a.blocked)).toEqual([t("대화 내용이 없습니다"), null, null, null]);
  expect(tactActions({ ...note, polishOff: "p", summaryOff: "s", minutesOff: "m", enhanceOff: "e" }).map((a) => a.blocked)).toEqual(["p", "s", "m", "e"]);
  expect(tactActions({ ...note, memoNote: true, summaryOff: "s" })[0].blocked).toBe("s");
});
test("남은 교정 제안이 있으면 다시 교정하면 바뀐다고 알린다", () => {
  expect(tactActions({ ...note, polishAgain: true })[0].hint).toBe(POLISH_AGAIN_TITLE);
  expect(tactActions(note)[0].hint).not.toBe(POLISH_AGAIN_TITLE);
});
test("나중에 시작한 작업을 보여 준다", () => {
  const o = pushRunning(pushRunning([], "summary", true), "polish", true);
  expect(tactBusy(o, { polish: { done: 12, total: 40 }, ask: null })).toEqual({ state: "writing", text: polishRunning(12, 40) });
  expect(tactBusy(pushRunning(o, "polish", false), { polish: { done: 0, total: 0 }, ask: null }).text).toBe(t("요약 쓰는 중"));
});
test("다시 켜진 작업은 끝으로 옮긴다", () => expect(pushRunning(["summary", "polish"], "summary", true)).toEqual(["polish", "summary"]));
test("도는 작업이 없으면 쉰다", () => expect(tactBusy([], { polish: { done: 0, total: 0 }, ask: null })).toEqual({ state: "idle", text: null }));
test("질문 단계가 얼굴 상태가 된다", () => {
  expect(tactBusy(["ask"], { polish: { done: 0, total: 0 }, ask: "retrieve" }).state).toBe("retrieve");
  expect(tactBusy(["ask"], { polish: { done: 0, total: 0 }, ask: "starting" })).toEqual({ state: "thinking", text: t("답하는 중") });
  expect(tactBusy(["ask"], { polish: { done: 0, total: 0 }, ask: "answer" }).state).toBe("writing");
});
test("단추 이름은 일하는 동안 진행 글을 담는다", () => {
  expect(tactName(null)).toBe(t("택트"));
  expect(tactName(polishRunning(12, 40))).toBe(t("택트 · {busy}", { busy: polishRunning(12, 40) }));
});
test("스마트 교정 줄에만 현재 AI 공급자 표시(meta)를 붙인다", () => {
  const list = tactActions({ ...note, polishProvider: "직접 입력 · 127.0.0.1:8317" });
  expect(list.find((a) => a.id === "polish")?.meta).toBe("직접 입력 · 127.0.0.1:8317");
  expect(list.filter((a) => a.id !== "polish").every((a) => a.meta == null)).toBe(true);
});
