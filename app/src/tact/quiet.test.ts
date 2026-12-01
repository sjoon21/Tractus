// 홈 택트의 조용히 하기와 눌렀을 때 통 튀기 (docs/design/tact.md "홈 자리")
import { describe, expect, test } from "vitest";
import { poke, sampleBot } from "./engine";
import { QUIET_AFTER_MS, stepQuiet } from "./follow";

const center = (o: Parameters<typeof sampleBot>[0]) => {
  const f = sampleBot(o);
  return { y: f.offY, eye: f.eyes[0]!.matrix };
};

describe("조용히 하기", () => {
  test("20초 전에는 깨어 있고, 지나면 천천히 1로 간다", () => {
    let q = 0;
    for (let i = 0; i < 60; i++) q = stepQuiet(q, QUIET_AFTER_MS - 1, 1 / 30);
    expect(q).toBe(0);
    q = stepQuiet(q, QUIET_AFTER_MS, 1 / 30);
    expect(q).toBeGreaterThan(0);
    expect(q).toBeLessThan(0.1);
    for (let i = 0; i < 300; i++) q = stepQuiet(q, QUIET_AFTER_MS, 1 / 30);
    expect(q).toBeGreaterThan(0.99);
    // 포인터가 움직이면 다시 깨어난다
    expect(stepQuiet(q, 0, 1 / 30)).toBeLessThan(q);
  });

  test("조용하면 idle 시선이 정면에 머물고 숨쉬기만 남는다", () => {
    const eyes = new Set<string>();
    const bodies = new Set<string>();
    for (let t = 0; t < 12; t += 0.37) {
      const f = sampleBot({ state: "idle", time: t, seed: 3, quiet: 1 });
      eyes.add(f.eyes[0]!.matrix);
      bodies.add(f.bodyPath);
    }
    expect(eyes.size).toBe(1);
    expect(bodies.size).toBeGreaterThan(1);
    expect(center({ state: "idle", time: 5, seed: 3, quiet: 0 }).eye).not.toBe(center({ state: "idle", time: 5, seed: 3, quiet: 1 }).eye);
  });
});

describe("통 튀기", () => {
  test("0.6초 동안 한 번 오르고 내려온다. 동작 줄이기에서는 튀지 않는다", () => {
    expect(poke(undefined)).toBe(0);
    expect(poke(0)).toBe(0);
    expect(poke(0.3)).toBeGreaterThan(0.06);
    expect(poke(0.6)).toBe(0);
    const at = (pokeAge?: number, reducedMotion = false) => center({ state: "idle", time: 2, seed: 1, pokeAge, reducedMotion }).y;
    expect(at(0.3)).toBeLessThan(at());
    expect(at(0.3, true)).toBe(at(undefined, true));
  });
});
