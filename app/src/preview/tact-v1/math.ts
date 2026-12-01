// 비교용 v1 고정본 (tact-lab.html): app/src/tact/math.ts를 83662af에서 그대로 얼렸다. 고치지 않는다
// bot-lab에서 옮김 (docs/design/tact.md)
export const TAU = Math.PI * 2;

export const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;

export const clamp = (v: number, min: number, max: number): number =>
  v < min ? min : v > max ? max : v;

export const smoothstep = (edge0: number, edge1: number, x: number): number => {
  const t = clamp((x - edge0) / (edge1 - edge0), 0, 1);
  return t * t * (3 - 2 * t);
};

export const easeOutCubic = (t: number): number => {
  const k = 1 - clamp(t, 0, 1);
  return 1 - k * k * k;
};

export const easeInOutSine = (t: number): number =>
  0.5 * (1 - Math.cos(Math.PI * clamp(t, 0, 1)));

export const easeOutBack = (t: number): number => {
  const k = clamp(t, 0, 1) - 1;
  const c = 1.70158;
  return 1 + (c + 1) * k * k * k + c * k * k;
};

export const r2 = (n: number): number => Math.round(n * 100) / 100;

export function createRng(seed: number): () => number {
  let s = seed >>> 0;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 4294967296;
  };
}
