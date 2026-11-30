import { expect, test } from "vitest";
import { effectiveDockPos, nearestDockPos, readDockPos, readTalk, writeDockPos, writeTalk } from "./prefs";

const memStore = (init: Record<string, string> = {}) => {
  const m = new Map(Object.entries(init));
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), m };
};
const broken = { getItem: () => { throw new Error("x"); }, setItem: () => { throw new Error("x"); } };

test("저장소가 막혀도 기본값", () => {
  expect(readDockPos(broken)).toBe("center");
  expect(readTalk(broken)).toBe(true);
  expect(() => writeDockPos("left", broken)).not.toThrow();
  expect(() => writeTalk(false, broken)).not.toThrow();
});
test("모르는 값은 가운데", () => expect(readDockPos(memStore({ "tractus.dock.pos": "top" }))).toBe("center"));
test("쓴 값을 다시 읽는다", () => {
  const s = memStore();
  writeDockPos("side", s);
  expect(readDockPos(s)).toBe("side");
  writeTalk(false, s);
  expect(s.m.get("tractus.tact.talk")).toBe("0");
  expect(readTalk(s)).toBe(false);
  writeTalk(true, s);
  expect(readTalk(s)).toBe(true);
});
test("가장 가까운 자리", () => {
  const r = { left: 0, top: 0, width: 1000, height: 600 };
  expect(nearestDockPos(950, 300, r)).toBe("side");
  expect(nearestDockPos(950, 580, r)).toBe("right");
  expect(nearestDockPos(100, 580, r)).toBe("left");
  expect(nearestDockPos(500, 580, r)).toBe("center");
});
test("좁은 창에서 세로는 가운데로 그리되 선택은 남는다", () => {
  expect(effectiveDockPos("side", true)).toBe("center");
  expect(effectiveDockPos("side", false)).toBe("side");
  expect(effectiveDockPos("left", true)).toBe("left");
});
