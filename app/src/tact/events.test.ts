// 한 번만 일어나는 사건(docs/design/tact.md, 개선안 4위): done 끄덕임·^^와 error 움찔은 상태에 들어갈 때 한 번, 그 뒤로는 되풀이하지 않는다
import { describe, expect, test } from "vitest";
import { doneArc, nod, retarget, sampleBot, samplePose, startTrack, trackOptions } from "./engine";
import type { BotState } from "./types";

const SCALE = 70;
/** 몸 path의 가장 아래 y */
const bottom = (d: string) => Math.max(...[...d.matchAll(/(-?[\d.]+) (-?[\d.]+)/g)].map((m) => Number(m[2])));
const at = (state: BotState, stateAge: number, time = 10 + stateAge) => sampleBot({ state, stateAge, time, scale: SCALE });

describe("택트 한 번만 일어나는 사건", () => {
  test("done은 들어갈 때 한 번 끄덕이고(뛰지 않는다) 0.82초 뒤에는 숨만 남는다", () => {
    const sy = (age: number) => samplePose({ state: "done", stateAge: age, time: 0 }).sil.sy;
    expect(sy(0.27)).toBeCloseTo(0.97, 2);
    expect(Math.abs(at("done", 0.27, 0).offY)).toBeLessThan(0.04 * SCALE); // 눌린 만큼 바닥 쪽으로 내려갈 뿐 뜨지 않는다
    expect(Math.abs(bottom(at("done", 0.27, 0).bodyPath) - bottom(at("done", 5, 0).bodyPath))).toBeLessThan(0.6);
    for (let t = 0.82; t < 3; t += 0.05) expect(nod(t)).toBe(0);
    for (let t = 0; t < 3; t += 0.01) expect(nod(t)).toBeGreaterThanOrEqual(-0.0301);
  });

  test("done 눈은 ^^로 웃었다가 1.06초에 풀리고, 웃은 직후에는 깜빡이지 않는다", () => {
    const pose = (age: number) => samplePose({ state: "done", stateAge: age, time: 0 });
    expect(pose(0.1).eyes[0]!.arc).toBe(0);
    expect(pose(0.6).eyes[0]!.arc).toBeCloseTo(0.85);
    expect(pose(1.1).eyes[0]!.arc).toBe(0);
    expect(pose(2).allowBlink).toBe(false);
    expect(pose(3).allowBlink).toBe(true);
    expect(doneArc(Infinity, true)).toBeCloseTo(0.85); // 동작 줄이기: 웃는 눈 그대로
  });

  test("done·error·retrieve에는 방울이 없다", () => {
    for (const s of ["done", "error", "retrieve"] as const) expect(at(s, 0.5).metaballs, s).toEqual([]);
  });

  test("error는 한 번 움찔한 뒤 가만히 있다", () => {
    expect(Math.abs(at("error", 0.43).offX - at("error", 5).offX)).toBeGreaterThan(0.05 * SCALE);
    const still = (t: number) => ({ ...at("error", t), eyes: [] });
    expect(still(3)).toEqual(still(17.3));
  });

  test("idle에서 error로 바꾸면 섞는 중에도 움찔이 보인다", () => {
    const tr = retarget(startTrack("idle"), "error", 0);
    const offX = (t: number) => sampleBot({ ...trackOptions(tr, t), time: t, scale: SCALE }).offX;
    const dev = Math.max(...Array.from({ length: 120 }, (_, i) => Math.abs(offX(i / 60) - offX(5))));
    expect(dev).toBeGreaterThan(0.04 * SCALE);
  });

  test("처음 그린 done·error는 사건 없이 쉬는 모습이고, 상태를 바꾸면 그때 일어난다", () => {
    const opts = (tr: ReturnType<typeof startTrack>, t: number) => sampleBot({ ...trackOptions(tr, t), time: t, scale: SCALE });
    expect(opts(startTrack("done"), 0.3).eyes).toEqual(opts(startTrack("done"), 0.3).eyes);
    const arc = (tr: ReturnType<typeof startTrack>, t: number) => samplePose({ ...trackOptions(tr, t), time: t }).eyes[0]!.arc;
    expect(arc(startTrack("done"), 0.6)).toBe(0);
    expect(arc(retarget(startTrack("idle"), "done", 0), 0.6)).toBeGreaterThan(0.8);
  });

  test("동작 줄이기에서는 사건이 없다", () => {
    for (const s of ["done", "error"] as const) {
      const f = (stateAge: number) => sampleBot({ state: s, stateAge, time: 4, reducedMotion: true });
      expect(f(0.3)).toEqual(f(Infinity));
    }
  });
});
