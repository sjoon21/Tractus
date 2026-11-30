// 택트 메뉴의 지름길: 패널이 요청을 한 번만, 준비된 뒤에 처리한다.
import { expect, test } from "vitest";
import { requestToRun, type TactRequest } from "./actions";

const req = (nonce: number, action: TactRequest["action"] = "summary"): TactRequest => ({ action, nonce });
test("한 번만 실행한다", () => {
  expect(requestToRun(req(1), "summary", 0, true, false)).toBe("run");
  expect(requestToRun(req(1), "summary", 1, true, false)).toBe("none");
});
test("마운트 전·읽기 전에는 기다린다", () => expect(requestToRun(req(2), "summary", 1, false, false)).toBe("wait"));
test("다른 동작의 요청은 무시한다", () => expect(requestToRun(req(3), "minutes", 2, true, true)).toBe("none"));
test("결과가 있으면 다시 만들지 않는다", () => expect(requestToRun(req(3, "minutes"), "minutes", 2, true, true)).toBe("open"));
test("요청이 없으면 아무것도 하지 않는다", () => expect(requestToRun(null, "ask", 0, true, false)).toBe("none"));
