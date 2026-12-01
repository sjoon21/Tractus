// 대기 동작(docs/design/tact.md, 개선안 3위): seed 깜빡임·시선 배회·부피 보존 숨이 결정적이고 택트마다 어긋나는지
import { describe, expect, test } from "vitest";
import { samplePose, sampleBot } from "./engine";
import { blinkAt, seedPhase } from "./eyes";
import { loopNoise, noise } from "./math";

const DT = 1 / 60;
/** 60초 동안 눈이 감긴(<0.6) 프레임 번호 */
const closed = (seed: number, rate = 1) => {
  const out = new Set<number>();
  for (let i = 0; i < 60 / DT; i++) if (blinkAt(seed, i * DT, rate) < 0.6) out.add(i);
  return out;
};
/** 60초 동안 깜빡임 시작 횟수 */
const blinks = (seed: number, rate = 1) => {
  let n = 0;
  for (let i = 1, prev = 1; i < 60 / DT; i++) {
    const v = blinkAt(seed, i * DT, rate);
    if (prev === 1 && v < 1) n++;
    prev = v;
  }
  return n;
};

describe("택트 대기 동작", () => {
  test("noise·loopNoise는 같은 입력에 같은 값이고 범위 안이다", () => {
    expect(noise(7, 3)).toBe(noise(7, 3));
    expect(noise(7, 3)).not.toBe(noise(8, 3));
    for (let n = -50; n < 50; n++) expect(noise(1, n)).toBeGreaterThanOrEqual(0), expect(noise(1, n)).toBeLessThan(1);
    for (let t = 0; t < 30; t += 0.37) expect(Math.abs(loopNoise(t, [6.1, 9.7], 3))).toBeLessThanOrEqual(1);
  });

  test("두 seed는 다른 때 깜빡인다", () => {
    const [a, b] = [closed(11), closed(12)];
    expect(a.size).toBeGreaterThan(0);
    const both = [...a].filter((i) => b.has(i)).length;
    expect(both / a.size).toBeLessThan(0.15);
  });

  test("4.2초 칸마다 한 번(가끔 두 번), 상태별 빠르기를 따른다", () => {
    const n = blinks(5);
    expect(n).toBeGreaterThanOrEqual(14);
    expect(n).toBeLessThanOrEqual(28);
    expect(blinks(5, 0.7)).toBeLessThan(n);
    expect(blinks(5, 1.3)).toBeGreaterThan(n);
    // 20%는 0.3초 뒤에 한 번 더: seed 몇 개 중에는 칸 수보다 많이 깜빡이는 것이 있다
    expect([1, 2, 3, 4, 5, 6, 7, 8].some((s) => blinks(s) > Math.floor(60 / 4.2))).toBe(true);
  });

  test("깜빡임은 0.18초이고 감는 쪽이 짧다, 시계 시작(seed 위상)에는 감지 않는다", () => {
    const seed = 3;
    for (const s of [0, 1, 2, 3, 99]) expect(blinkAt(s, seedPhase(s))).toBe(1);
    let i = 0;
    while (blinkAt(seed, i * 0.001) === 1) i++;
    const start = i;
    while (blinkAt(seed, i * 0.001) > 0.01) i++;
    const shut = i;
    while (blinkAt(seed, i * 0.001) < 1) i++;
    expect((i - start) / 1000).toBeCloseTo(0.18, 1);
    expect(shut - start).toBeLessThan(i - shut);
  });

  test("같은 seed·시각이면 같은 프레임, seed가 다르면 시선이 다르다", () => {
    expect(sampleBot({ state: "idle", time: 7.7, seed: 4 })).toEqual(sampleBot({ state: "idle", time: 7.7, seed: 4 }));
    const gaze = (seed: number) => samplePose({ state: "idle", time: 20, seed }).gaze;
    expect(gaze(4)).not.toEqual(gaze(5));
  });

  test("숨쉬기는 부피를 지킨다(가로·세로가 반대로)", () => {
    for (let t = 0; t < 8; t += 0.3) {
      const { sx, sy } = samplePose({ state: "idle", time: t }).sil;
      expect(Math.abs(sx * sy - 1)).toBeLessThan(0.006);
      expect(Math.abs(sy - 1)).toBeLessThanOrEqual(0.0221);
    }
  });

  test("동작 줄이기에서는 멈춘 얼굴이다(시각이 달라도 같은 그림)", () => {
    const at = (time: number) => sampleBot({ state: "idle", time, seed: 9, reducedMotion: true });
    expect(at(1)).toEqual({ ...at(13.4), state: "idle" });
  });
});
