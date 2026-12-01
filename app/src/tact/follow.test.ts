// 포인터 따라보기(docs/design/tact.md, 개선안 8위): 눈 기준·포화·프레임레이트 무관·NaN·동작 줄이기
import { describe, expect, test } from "vitest";
import { sampleBot } from "./engine";
import { ATTENTION_TAU, EYE_ORIGIN, FOLLOW_REST, GAZE_TAU, MIN_REACH, applyLook, followLook, pointerLook, stepFollow, type Follow } from "./follow";

const box = { left: 100, top: 100, width: 192, height: 192 };
const eye = { x: box.left + box.width * EYE_ORIGIN.x, y: box.top + box.height * EYE_ORIGIN.y };
const run = (s: Follow, t: { x: number; y: number } | null, sec: number, fps: number) => {
  for (let i = 0; i < Math.round(sec * fps); i++) s = stepFollow(s, t, 1 / fps);
  return s;
};

describe("포인터 따라보기", () => {
  test("눈 높이의 포인터는 수평이고, 멀어지면 1 아래로 포화한다", () => {
    expect(pointerLook({ x: eye.x + 50, y: eye.y }, box)!.y).toBeCloseTo(0, 9);
    const far = pointerLook({ x: eye.x + 1e5, y: eye.y + 1e5 }, box)!;
    expect(Math.hypot(far.x, far.y)).toBeLessThanOrEqual(1 + 1e-12);
    expect(Math.hypot(far.x, far.y)).toBeGreaterThan(0.99);
    // 반경 거리에서 tanh(1)
    expect(pointerLook({ x: eye.x + 192, y: eye.y }, box)!.x).toBeCloseTo(Math.tanh(1), 6);
  });

  test("작은 상자도 반경은 160px 이상이다", () => {
    const small = { left: 0, top: 0, width: 36, height: 36 };
    const p = pointerLook({ x: 36 * EYE_ORIGIN.x + MIN_REACH, y: 36 * EYE_ORIGIN.y }, small)!;
    expect(p.x).toBeCloseTo(Math.tanh(1), 6);
  });

  test("상자가 0이거나 값이 NaN이면 목표를 버린다", () => {
    expect(pointerLook({ x: 10, y: 10 }, { left: 0, top: 0, width: 0, height: 0 })).toBeNull();
    expect(pointerLook({ x: NaN, y: 10 }, box)).toBeNull();
    expect(pointerLook(null, box)).toBeNull();
    const s = stepFollow({ x: 0.3, y: 0.2, attention: 0.5 }, { x: NaN, y: 0 }, 1 / 60);
    expect(Number.isFinite(s.x) && Number.isFinite(s.y) && Number.isFinite(s.attention)).toBe(true);
    expect(stepFollow(FOLLOW_REST, { x: 1, y: 0 }, NaN)).toEqual(FOLLOW_REST);
    expect(applyLook("idle", { yaw: 1, pitch: 2, roll: 3 }, { x: NaN, y: 0, weight: 1 }).gaze).toEqual({ yaw: 1, pitch: 2, roll: 3 });
  });

  test("시선 τ 0.12초·주목도 τ 0.3초, 30fps와 60fps가 같은 곳에 간다", () => {
    const one = stepFollow(FOLLOW_REST, { x: 1, y: 0 }, 0.05);
    expect(one.x).toBeCloseTo(1 - Math.exp(-0.05 / GAZE_TAU), 9);
    expect(one.attention).toBeCloseTo(1 - Math.exp(-0.05 / ATTENTION_TAU), 9);
    const a = run(FOLLOW_REST, { x: 0.6, y: -0.4 }, 0.5, 30);
    const b = run(FOLLOW_REST, { x: 0.6, y: -0.4 }, 0.5, 60);
    expect(a.x).toBeCloseTo(b.x, 9);
    expect(a.attention).toBeCloseTo(b.attention, 9);
  });

  test("포인터가 떠나면 쉬는 모습으로 돌아가고 look이 없어진다", () => {
    const on = run(FOLLOW_REST, { x: 0.8, y: 0.2 }, 2, 60);
    expect(followLook(on)!.weight).toBeGreaterThan(0.99);
    expect(followLook(run(on, null, 4, 60))).toBeNull();
  });

  test("눈은 범위의 70%, 쉬는 흔들림은 30%만 남고, 다른 상태에서는 덜 섞는다", () => {
    const pose = { yaw: 10, pitch: -4, roll: 2 };
    const idle = applyLook("idle", pose, { x: 1, y: 0, weight: 1 });
    expect(idle.gaze.yaw).toBeCloseTo(10 * 0.3 + 26 * 0.7, 9);
    expect(idle.leanX).toBeGreaterThan(0);
    const think = applyLook("thinking", pose, { x: 1, y: 0, weight: 1 });
    expect(think.gaze.yaw).toBeLessThan(idle.gaze.yaw);
    expect(applyLook("idle", pose, null)).toEqual({ gaze: pose, leanX: 0, leanY: 0 });
  });

  test("오른쪽을 보면 몸과 눈이 오른쪽으로 가고, 동작 줄이기에서는 무시한다", () => {
    const base = { state: "idle" as const, time: 3, seed: 7, scale: 70, size: 192 };
    const rest = sampleBot(base);
    const look = sampleBot({ ...base, look: { x: 1, y: 0, weight: 1 } });
    expect(look.offX).toBeGreaterThan(rest.offX);
    const ex = (f: typeof rest) => f.eyes.reduce((s, e) => s + Number(e.matrix.match(/-?[\d.]+/g)![4]), 0);
    expect(ex(look)).toBeGreaterThan(ex(rest));
    const still = sampleBot({ ...base, reducedMotion: true });
    expect(sampleBot({ ...base, reducedMotion: true, look: { x: 1, y: 0, weight: 1 } })).toEqual(still);
  });
});
