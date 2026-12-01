// 한 번만 일어나는 사건(docs/design/tact.md, 개선안 4위): done 깡충·error 움찔은 상태에 들어갈 때 한 번, 그 뒤로는 되풀이하지 않는다
import { describe, expect, test } from "vitest";
import { hop, retarget, sampleBot, samplePose, startTrack, trackOptions } from "./engine";
import type { BotState } from "./types";

const SCALE = 70;
/** 몸 path의 가장 아래 y */
const bottom = (d: string) => Math.max(...[...d.matchAll(/(-?[\d.]+) (-?[\d.]+)/g)].map((m) => Number(m[2])));
const at = (state: BotState, stateAge: number, time = 10 + stateAge) => sampleBot({ state, stateAge, time, scale: SCALE });

describe("택트 한 번만 일어나는 사건", () => {
  test("done은 들어갈 때 한 번 뛰고, 그 뒤로는 다시 뛰지 않는다", () => {
    const lift = (from: number, to: number) => Math.min(...Array.from({ length: Math.round((to - from) * 60) }, (_, i) => at("done", from + i / 60).offY));
    expect(lift(0, 0.6)).toBeLessThan(-0.1 * SCALE);
    expect(lift(2, 30)).toBeGreaterThan(-0.02 * SCALE); // 쉬는 숨(바닥 기준)만 남는다
  });

  test("착지할 때 바닥을 기준으로 찌그러진다(sy −9%, sx +7%)", () => {
    const land = 0.12 + 0.36 + 0.12;
    const { sx, sy } = samplePose({ state: "done", stateAge: land, time: 0 }).sil;
    expect(sy).toBeCloseTo(0.91, 2);
    expect(sx).toBeCloseTo(1.07, 2);
    expect(Math.abs(bottom(at("done", land, 0).bodyPath) - bottom(at("done", 5, 0).bodyPath))).toBeLessThan(0.6);
    expect(hop(3)).toEqual({ lift: 0, stretch: 0, land: Infinity });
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
    expect(opts(startTrack("done"), 0.3).offY).toBeGreaterThan(-0.02 * SCALE);
    expect(opts(retarget(startTrack("idle"), "done", 0), 0.3).offY).toBeLessThan(-0.05 * SCALE);
  });

  test("동작 줄이기에서는 사건이 없다", () => {
    for (const s of ["done", "error"] as const) {
      const f = (stateAge: number) => sampleBot({ state: s, stateAge, time: 4, reducedMotion: true });
      expect(f(0.3)).toEqual(f(Infinity));
    }
  });
});
