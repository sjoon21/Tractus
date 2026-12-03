import { describe, expect, test } from "vitest";
import { getPalette, renderEyesMarkup, renderPlushBodyMarkup, sampleBot } from "./engine";
import { eyeCenters, renderCheeksMarkup, renderHeadsetMarkup, renderInnerEarsMarkup, renderSeamMarkup } from "./gear";
import type { BlobShape, BotState } from "./types";

const STATES: BotState[] = ["idle", "retrieve", "thinking", "writing", "done", "error"];
const SHAPES: BlobShape[] = ["round", "soft-drop", "squircle", "pebble"];
const all = (s: BotState, shape: BlobShape = "soft-drop") => {
  const f = sampleBot({ state: s, time: 1.3, style: { shape } });
  const p = getPalette(s);
  return (
    renderPlushBodyMarkup(f, p, "f", "g") +
    renderInnerEarsMarkup(f.gear, s === "error") +
    renderSeamMarkup(f.gear, p.line, 1.5) +
    renderHeadsetMarkup(f.gear, p.gear, p.led, 2, true, "h") +
    renderCheeksMarkup(eyeCenters(f.eyes), f.scale) +
    renderEyesMarkup(f, p)
  );
};

describe("택트 엔진", () => {
  test("같은 시각이면 같은 프레임", () => expect(sampleBot({ state: "idle", time: 2 })).toEqual(sampleBot({ state: "idle", time: 2 })));
  test("모든 모양 × 상태에 NaN이 없고 goo 필터를 쓴다", () => {
    for (const shape of SHAPES) for (const s of STATES) { const m = all(s, shape); expect(m).not.toContain("NaN"); expect(m).toContain('filter="url(#f)"'); }
  });
  test("색은 토큰이고 style 속성으로 쓴다 (표현 속성의 var()는 믿지 않는다)", () => {
    expect(all("idle")).toContain('style="fill:var(--tact)"');
    expect(all("idle")).toContain('style="fill:var(--tact-led)"');
    expect(all("error")).toContain('style="fill:var(--tact-muted)"');
    for (const s of STATES) expect(all(s)).not.toMatch(/#[0-9a-f]{6}/i); // 몸·귀·헤드셋·볼·눈에 hex 없음
  });
  test("몸 기울기(bodyRot)가 유한하며 오류·찾기에서 기울어진다", () => {
    for (const s of STATES) expect(Number.isFinite(sampleBot({ state: s, time: 1 }).bodyRot)).toBe(true);
    expect(sampleBot({ state: "error", time: 1 }).bodyRot).not.toBe(0);
  });
  test("상태 전환 중간 프레임이 이어진다", () => {
    const at = (blend: number) => sampleBot({ state: "writing", prevState: "idle", blend, time: 1 }).bodyPath;
    expect(at(0)).not.toBe(at(1)); expect(at(0.5)).not.toContain("NaN");
  });
});
