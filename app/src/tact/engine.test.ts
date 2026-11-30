import { describe, expect, test } from "vitest";
import { getPalette, renderDotsMarkup, renderEyesMarkup, renderMetaballBodyMarkup, renderRingsMarkup, sampleBot } from "./engine";
import type { BlobShape, BotState } from "./types";

const STATES: BotState[] = ["idle", "retrieve", "thinking", "writing", "done", "error"];
const SHAPES: BlobShape[] = ["round", "soft-drop", "squircle", "pebble"];
const all = (s: BotState, shape: BlobShape = "soft-drop") => {
  const f = sampleBot({ state: s, time: 1.3, style: { shape } });
  const p = getPalette(s);
  return renderRingsMarkup(f, "r") + renderMetaballBodyMarkup(f, p, "f", "g") + renderEyesMarkup(f, p) + renderDotsMarkup(f, p);
};

describe("택트 엔진", () => {
  test("같은 시각이면 같은 프레임", () => expect(sampleBot({ state: "idle", time: 2 })).toEqual(sampleBot({ state: "idle", time: 2 })));
  test("모든 모양 × 상태에 NaN이 없고 goo 필터를 쓴다", () => {
    for (const shape of SHAPES) for (const s of STATES) { const m = all(s, shape); expect(m).not.toContain("NaN"); expect(m).toContain('filter="url(#f)"'); }
  });
  test("색은 토큰이고 style 속성으로 쓴다 (표현 속성의 var()는 믿지 않는다)", () => {
    expect(all("idle")).toContain('style="fill:var(--tact)"');
    expect(all("error")).toContain('style="fill:var(--tact-muted)"');
    for (const s of STATES) expect(all(s)).not.toMatch(/#[0-9a-f]{6}/i); // 몸·눈·점·링에 hex 없음 (gloss 정의는 부품의 <defs>에 있다)
  });
  test("thinking은 점 없이 메타볼 3개", () => { const f = sampleBot({ state: "thinking", time: 1 }); expect(f.dots).toEqual([]); expect(f.metaballs).toHaveLength(3); });
  test("상태 전환 중간 프레임이 이어진다", () => {
    const at = (blend: number) => sampleBot({ state: "writing", prevState: "idle", blend, time: 1 }).bodyPath;
    expect(at(0)).not.toBe(at(1)); expect(at(0.5)).not.toContain("NaN");
  });
});
