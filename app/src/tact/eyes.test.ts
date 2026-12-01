// 눈 모핑(docs/design/tact.md, 개선안 2위): 표정 사이가 바꿔치기 없이 이어지는지, 상태별 표정 표가 지켜지는지
import { describe, expect, test } from "vitest";
import { samplePose, sampleBot } from "./engine";
import { eyeOutline, eyePoints, lerpEye, type EyeSpec } from "./eyes";
import type { BotState } from "./types";

const STATES: BotState[] = ["idle", "retrieve", "thinking", "writing", "done", "error"];
const SCALE = 70;
const pts = (e: EyeSpec, open = e.open, min = 0) => eyePoints(e, e.w * SCALE, e.h * SCALE, open, min);
const eyesOf = (state: BotState) => samplePose({ state, time: 1.3 }).eyes;
const size = (p: [number, number][]) => {
  const xs = p.map((q) => q[0]);
  const ys = p.map((q) => q[1]);
  return { w: Math.max(...xs) - Math.min(...xs), h: Math.max(...ys) - Math.min(...ys) };
};

describe("택트 눈", () => {
  test("모든 표정이 같은 path 구조(40점 Q 곡선)다", () => {
    for (const s of STATES)
      for (const e of eyesOf(s)) {
        const d = eyeOutline(e, e.w * SCALE, e.h * SCALE, e.open);
        expect(d.match(/Q/g), s).toHaveLength(40);
        expect(d).not.toContain("NaN");
      }
  });

  test("모든 상태 쌍에서 섞기 1/60 걸음마다 눈 윤곽이 조금씩만 움직인다", () => {
    for (const a of STATES)
      for (const b of STATES) {
        if (a === b) continue;
        const [ea, eb] = [eyesOf(a), eyesOf(b)];
        for (const i of [0, 1]) {
          let prev = pts(lerpEye(ea[i]!, eb[i]!, 0));
          for (let k = 1; k <= 60; k++) {
            const cur = pts(lerpEye(ea[i]!, eb[i]!, k / 60));
            const worst = Math.max(...cur.map((p, j) => Math.hypot(p[0] - prev[j]![0], p[1] - prev[j]![1])));
            expect(worst, `${a}→${b} 눈${i} ${k}/60`).toBeLessThan(1);
            prev = cur;
          }
        }
      }
  });

  test("done은 반원, writing은 틈, 알약보다 낮다", () => {
    const h = (s: BotState) => size(pts(eyesOf(s)[0]!)).h;
    expect(samplePose({ state: "done", stateAge: 0.6, time: 0 }).eyes[0]!.arc).toBeCloseTo(0.85);
    expect(eyesOf("writing")[0]!.slit).toBeCloseTo(0.4);
    expect(eyesOf("retrieve")[0]!.slit).toBeCloseTo(0.2);
    expect(h("writing")).toBeLessThan(h("idle"));
  });

  test("thinking은 두 눈을 다르게 찡그린다", () => {
    const [l, r] = eyesOf("thinking");
    expect(l!.squint).not.toBeCloseTo(r!.squint);
    expect(size(pts(l!)).h).not.toBeCloseTo(size(pts(r!)).h);
  });

  test("error 눈은 가로세로비가 1.7을 넘어 기울기가 읽힌다", () => {
    for (const e of eyesOf("error")) {
      const s = size(pts(e));
      expect(s.w / s.h).toBeGreaterThan(1.7);
    }
  });

  test("16px에서도 감은 눈·틈이 최소 두께를 지킨다", () => {
    const min = (1.2 * 200) / 16;
    expect(size(pts(eyesOf("writing")[0]!, 0, min)).h).toBeGreaterThanOrEqual(min - 0.01);
    const f = sampleBot({ state: "writing", time: 1.3, scale: SCALE, size: 16 });
    const ys = f.eyes[0]!.d.match(/-?[\d.]+/g)!.map(Number).filter((_, i) => i % 2 === 1);
    expect(Math.max(...ys) - Math.min(...ys)).toBeGreaterThanOrEqual(min - 0.1);
  });

  test("동작 줄이기에서는 멈춘 얼굴이지만 표정은 상태를 따른다", () => {
    const still = (s: BotState, t: number) => sampleBot({ state: s, time: t, reducedMotion: true }).eyes.map((e) => e.d);
    expect(still("thinking", 1)).toEqual(still("thinking", 5));
    expect(still("done", 1)).not.toEqual(still("idle", 1));
  });
});
