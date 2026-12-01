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

export const r2 = (n: number): number => Math.round(n * 100) / 100;

/** seed와 정수 n으로 정해지는 0..1 값(해시, 상태 없음). 같은 (seed, n)이면 언제나 같다 */
export function noise(seed: number, n: number): number {
  let h = Math.imul((seed | 0) ^ 0x9e3779b9, 0x85ebca6b) ^ Math.imul(n | 0, 0xc2b2ae35);
  h = Math.imul(h ^ (h >>> 16), 0x7feb352d);
  h = Math.imul(h ^ (h >>> 15), 0x846ca68b);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

/** 서로 나누어떨어지지 않는 주기(초)의 사인 평균(-1..1). 주기가 어긋나 반복이 눈에 띄지 않는다 */
export const loopNoise = (t: number, periods: number[], seed = 0): number =>
  periods.reduce((s, p, i) => s + Math.sin((TAU * t) / p + noise(seed, i) * TAU), 0) / periods.length;
