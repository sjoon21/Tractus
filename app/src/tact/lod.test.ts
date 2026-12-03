// 크기별 단계(docs/design/tact.md, 개선안 5위): 작은 택트는 몸·눈·깜빡임만 그리고, 키운 눈이 몸 밖으로 나가지 않는다
import { describe, expect, test } from "vitest";
import { LOD_FPS, SMALL_EYE_BOOST, getPalette, lodFor, renderBodyMarkup, sampleBot } from "./engine";
import { DEFAULT_STYLE, type BotState } from "./types";

const STATES: BotState[] = ["idle", "retrieve", "thinking", "writing", "done", "error"];
const pairs = (d: string) => [...d.matchAll(/(-?[\d.]+) (-?[\d.]+)/g)].map((m) => [Number(m[1]), Number(m[2])] as const);

/** 몸 path의 C 끝점(곡선이 지나는 점)으로 만든 다각형 안인지 */
function inside([x, y]: readonly [number, number], poly: (readonly [number, number])[]): boolean {
  let hit = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [xi, yi] = poly[i]!;
    const [xj, yj] = poly[j]!;
    if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) hit = !hit;
  }
  return hit;
}

describe("택트 크기별 단계", () => {
  test("≤20px 작음, 24–64px 보통, ≥96px 큼(60fps)", () => {
    expect([16, 20, 24, 36, 64, 96, 192].map(lodFor)).toEqual(["small", "small", "medium", "medium", "medium", "large", "large"]);
    expect([LOD_FPS.small, LOD_FPS.medium, LOD_FPS.large]).toEqual([30, 30, 60]);
  });

  test("작은 단계의 몸은 path 하나와 귀 원뿐이다(goo·광택·꼬리 없음)", () => {
    const html = renderBodyMarkup(sampleBot({ state: "retrieve", time: 3, scale: 70, size: 16 }), getPalette("retrieve"));
    expect(html.match(/<path /g)).toHaveLength(1);
    expect(html.match(/<circle /g)).toHaveLength(4); // 귀 2×2 (작은 아이콘에서는 0.4px 꼬리를 뺀다)
    expect(html).not.toMatch(/filter|url\(/);
    expect(SMALL_EYE_BOOST).toBeGreaterThan(DEFAULT_STYLE.eyeScale);
  });

  test("작은 단계에서 키운 눈은 어떤 상태·순간에도 몸 안에 있다", () => {
    for (const state of STATES)
      for (let i = 0; i < 240; i++) {
        const f = sampleBot({ state, stateAge: i / 30, time: 5 + i / 30, seed: 7, scale: 70, size: 16, style: { eyeScale: SMALL_EYE_BOOST } });
        const body = pairs(f.bodyPath).filter((_, k) => k % 3 === 0);
        for (const e of f.eyes.filter((e) => e.alpha > 0.02)) {
          const [a, b, c, d, tx, ty] = e.matrix.match(/-?[\d.]+/g)!.map(Number) as [number, number, number, number, number, number];
          for (const [x, y] of pairs(e.d)) expect(inside([a * x + c * y + tx, b * x + d * y + ty], body), `${state} ${i}`).toBe(true);
        }
      }
  }, 20_000); // 6상태 × 240프레임 × 점 판정이라 부하 높은 CI에서 5초를 넘는다
});
