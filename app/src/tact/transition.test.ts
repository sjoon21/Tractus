import { describe, expect, test } from "vitest";
import { BLEND_SEC, retarget, sampleBot, samplePose, startTrack, trackOptions, type Track } from "./engine";
import type { BotFrame, BotState } from "./types";

const STATES: BotState[] = ["idle", "retrieve", "thinking", "writing", "done", "error"];
const SCALE = 70;
const DT = 1 / 60;
const MAX_JUMP = 3;

const centers = (f: BotFrame): [number, number][] => [
  [f.offX, f.offY],
  ...f.eyes.map((e) => e.matrix.match(/-?[\d.]+/g)!.slice(4).map(Number) as [number, number]),
];

function maxJump(start: BotState, changes: [number, BotState][], from: number, until: number): number {
  let tr: Track = startTrack(start);
  let prev: [number, number][] | null = null;
  let worst = 0;
  for (let i = 0, t = from; t <= until; i++, t = from + i * DT) {
    for (const [at, next] of changes) if (at > t - DT && at <= t) tr = retarget(tr, next, at);
    const c = centers(sampleBot({ ...trackOptions(tr, t), time: t, scale: SCALE }));
    if (prev) c.forEach(([x, y], k) => (worst = Math.max(worst, Math.hypot(x - prev![k]![0], y - prev![k]![1]))));
    prev = c;
  }
  return worst;
}

const T = 3;

describe("택트 상태 전환", () => {
  test("섞기가 끝난 뒤 바꾸면 모든 상태 쌍이 이어진다", () => {
    for (const a of STATES) for (const b of STATES) if (a !== b) expect(maxJump(a, [[T, b]], T - 0.1, T + 0.6), `${a}→${b}`).toBeLessThan(MAX_JUMP);
  });
  test("섞는 도중(0.15초 뒤)에 또 바꿔도 이어진다", () => {
    for (const a of STATES)
      for (const b of STATES)
        for (const c of STATES)
          if (a !== b && b !== c) expect(maxJump(a, [[T, b], [T + 0.15, c]], T - 0.1, T + 0.8), `${a}→${b}→${c}`).toBeLessThan(MAX_JUMP);
  }, 20_000);
  test("0.1초 연타: retrieve→thinking→writing", () => {
    expect(maxJump("idle", [[T, "retrieve"], [T + 0.1, "thinking"], [T + 0.2, "writing"]], T - 0.1, T + 1)).toBeLessThan(MAX_JUMP);
  });
  test("바꾸는 순간의 프레임은 바로 앞 프레임과 같다", () => {
    const tr = retarget(startTrack("idle"), "thinking", T);
    const mid = T + BLEND_SEC / 2;
    const before = sampleBot({ ...trackOptions(tr, mid), time: mid });
    const after = sampleBot({ ...trackOptions(retarget(tr, "done", mid), mid), time: mid });
    expect(after.bodyPath).toBe(before.bodyPath);
    expect(after.eyes.map((e) => e.matrix)).toEqual(before.eyes.map((e) => e.matrix));
  });
  test("눈 모양이 크게 바뀌면 섞는 중간에 깜빡여 가리고, 작게 바뀌면 그대로 둔다", () => {
    const lid = (to: BotState, k: number) => samplePose({ ...trackOptions(retarget(startTrack("idle"), to, T), T + k * BLEND_SEC), time: T + k * BLEND_SEC }).lid;
    for (const to of ["thinking", "error"] as const) expect(lid(to, 0.5), to).toBeLessThan(0.2);
    expect(lid("done", 0.5)).toBe(1);
    expect(lid("thinking", 0.05)).toBe(1);
    expect(lid("thinking", 0.95)).toBe(1);
    expect(lid("writing", 0.5)).toBe(1);
  });
});
