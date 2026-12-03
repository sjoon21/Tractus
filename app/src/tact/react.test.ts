import { describe, expect, test } from "vitest";
import { eyeCenters, renderCheeksMarkup, sampleGear } from "./gear";
import { sampleBot } from "./engine";
import { REACTIONS, giggleShake, pickReaction, reactionLids } from "./react";

describe("홈 택트 누름 반응", () => {
  test("바로 앞과 같은 반응을 고르지 않는다", () => {
    for (const last of REACTIONS) for (const r of [0, 0.5, 0.999]) expect(pickReaction([], 10, last, r).kind).not.toBe(last);
  });
  test("2.5초 안에 다섯 번째로 누르면 뾰로통하고 센 것을 비운다", () => {
    expect(pickReaction([9, 9.5, 10, 10.5], 11, "hop", 0)).toEqual({ kind: "pout", taps: [] });
    expect(pickReaction([5, 9.5, 10, 10.5], 11, "hop", 0).kind).not.toBe("pout");
  });
  test("윙크는 오른눈만 감고, 끝나면 상태 눈꺼풀로 돌아간다", () => {
    expect(reactionLids("wink", 0.2)![1].up).toBeGreaterThan(1);
    expect(reactionLids("wink", 0.2)![0].up).toBe(0);
    expect(reactionLids("wink", 1)).toBeNull();
    expect(giggleShake("giggle", 2)).toBe(0);
  });
});

describe("귀·헤드셋", () => {
  const at = (state: "idle" | "retrieve" | "error", time: number, pokeAge?: number) => sampleBot({ state, time, scale: 70, pokeAge }).gear;
  const lift = (g: ReturnType<typeof at>) => -g.ears[1]!.y;
  test("찾을 때 귀가 쫑긋 서고, 오류면 처지고 불빛이 꺼진다", () => {
    expect(lift(at("retrieve", 1))).toBeGreaterThan(lift(at("idle", 1)));
    expect(lift(at("error", 1))).toBeLessThan(lift(at("idle", 1)));
    expect(at("error", 1).glow).toBe(0);
  });
  test("누르면 귀가 떨리고 1.6초 뒤 가라앉는다", () => {
    expect(at("idle", 1, 0.1).ears[0]!.x).not.toBeCloseTo(at("idle", 1).ears[0]!.x);
    expect(at("idle", 1, 2).ears[0]!.x).toBeCloseTo(at("idle", 1).ears[0]!.x);
  });
  test("귀가 붙어 있으면 곡선 골짜기 선이 있고, 쉬는 중에는 불빛이 꺼지고 찾을 때 켜지며 오류로 벌어지면 선이 없다", () => {
    for (let t = 0; t < 6; t += 0.37) {
      const g = at("idle", t);
      expect(g.seam).toMatch(/^M.*Q/);
      expect(g.glow).toBe(0);
    }
    expect(at("retrieve", 1).glow).toBeGreaterThan(0);
    expect(at("error", 3).seam).toBeNull();
  });
  test("시선이 돌아가면 귀·귀덮개가 2.5D 패럴랙스로 움직이고, 볼은 좌우가 뒤집히지 않는다", () => {
    const pts = [{ x: 0, y: -70 }, { x: 75, y: 0 }, { x: 0, y: 70 }, { x: -75, y: 0 }];
    const center = sampleGear({ state: "idle", pts, time: 0, reduced: true, gaze: { yaw: 0, pitch: 0, roll: 0 } });
    const right = sampleGear({ state: "idle", pts, time: 0, reduced: true, gaze: { yaw: 22, pitch: 0, roll: 0 } });
    // 오른쪽을 보면 왼쪽 귀덮개가 앞으로 나와 넓어지고 오른쪽 귀덮개는 좁아진다. 뒤쪽 귀 뿌리는 살짝 반대로 이동
    expect(right.cups[0]!.rx).toBeGreaterThan(center.cups[0]!.rx);
    expect(right.cups[1]!.rx).toBeLessThan(center.cups[1]!.rx);
    expect(right.ears[0]!.x).toBeLessThan(center.ears[0]!.x);
    // retrieve ±22° 시선에서 왼눈 x가 중심을 넘어도 왼볼은 늘 왼눈 바깥(<), 오른볼은 오른눈 바깥(>)
    for (let t = 0; t < 3; t += 0.1) {
      const f = sampleBot({ state: "retrieve", time: t, scale: 70 });
      const ec = eyeCenters(f.eyes);
      const cxs = [...renderCheeksMarkup(ec, f.scale).matchAll(/cx="(-?[\d.]+)"/g)].map((m) => Number(m[1]));
      expect(cxs).toHaveLength(2);
      expect(cxs[0]!).toBeLessThan(ec[0]!.x);
      expect(cxs[1]!).toBeGreaterThan(ec[1]!.x);
    }
  });
  test("동작 줄이기면 시각과 상관없이 같다", () => {
    const pts = [{ x: 0, y: -70 }, { x: 60, y: 0 }, { x: 0, y: 70 }, { x: -60, y: 0 }];
    const o = { state: "idle" as const, pts, reduced: true };
    expect(sampleGear({ ...o, time: 1 })).toEqual(sampleGear({ ...o, time: 7 }));
  });
});
