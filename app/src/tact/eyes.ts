import { clamp, lerp, noise, r2 } from "./math";

export interface HeadGaze {
  yaw: number;
  pitch: number;
  roll: number;
}

export interface EyeSpec {
  w: number;
  h: number;
  open: number;
  arc: number;
  slit: number;
  squint: number;
  tilt: number;
}

export interface EyePose {
  x: number;
  y: number;
  a: number;
  b: number;
  c: number;
  d: number;
  depth: number;
}

type Vec3 = [number, number, number];

const deg = (d: number): number => (d * Math.PI) / 180;

function spin(u: Vec3, v: Vec3, angle: number): [Vec3, Vec3] {
  const c = Math.cos(angle);
  const s = Math.sin(angle);
  return [
    [u[0] * c + v[0] * s, u[1] * c + v[1] * s, u[2] * c + v[2] * s],
    [v[0] * c - u[0] * s, v[1] * c - u[1] * s, v[2] * c - u[2] * s],
  ];
}

export function projectEyes(gaze: HeadGaze, scale: number, splitDeg = 16.5): [EyePose, EyePose] {
  let f: Vec3 = [0, 0, 1];
  let right: Vec3 = [1, 0, 0];
  let down: Vec3 = [0, 1, 0];

  [f, right] = spin(f, right, deg(gaze.yaw));
  [down, f] = spin(down, f, deg(gaze.pitch));
  [right, down] = spin(right, down, deg(gaze.roll));

  const build = (side: -1 | 1): EyePose => {
    const [ef, er] = spin(f, right, deg(splitDeg * side));
    return {
      x: ef[0] * scale,
      y: ef[1] * scale,
      a: er[0],
      b: er[1],
      c: down[0],
      d: down[1],
      depth: ef[2],
    };
  };

  return [build(-1), build(1)];
}

export const seedPhase = (seed: number): number => noise(seed, -1) * 10;

const BLINK_CELL = 4.2;
const BLINK_DUR = 0.18;
const DOUBLE_GAP = 0.3;

export function blinkAt(seed: number, t: number, rate = 1): number {
  const cell = BLINK_CELL / rate;
  const u = t - seedPhase(seed);
  const c = Math.floor(u / cell);
  const start = c * cell + 0.5 + noise(seed, c) * (cell - 0.55 - BLINK_DUR - DOUBLE_GAP);
  const starts = noise(seed + 1, c) < 0.2 ? [start, start + DOUBLE_GAP] : [start];
  for (const s of starts) {
    const k = (u - s) / BLINK_DUR;
    if (k >= 0 && k <= 1) return k < 0.45 ? 1 - k / 0.45 : (k - 0.45) / 0.55;
  }
  return 1;
}

const N = 40;
const DENSE = 48;
type Pt = [x: number, y: number, mid: number];

function outline(rx: number, mid: (u: number) => number, hw: (u: number) => number): Pt[] {
  const dense: Pt[] = [];
  for (let j = 0; j < DENSE * 4; j++) {
    const u = Math.sin((j / (DENSE * 4)) * Math.PI * 2);
    const below = j > DENSE && j <= DENSE * 3;
    const m = mid(u);
    dense.push([rx * u, m + (below ? 1 : -1) * hw(u), m]);
  }
  const len = dense.map((p, i) => Math.hypot(dense[(i + 1) % dense.length]![0] - p[0], dense[(i + 1) % dense.length]![1] - p[1]));
  const total = len.reduce((a, b) => a + b, 0);
  const out: Pt[] = [];
  let i = 0;
  let walked = 0;
  for (let k = 0; k < N; k++) {
    const want = (k / N) * total;
    while (walked + len[i]! < want) walked += len[i++]!;
    const a = dense[i]!;
    const b = dense[(i + 1) % dense.length]!;
    const f = len[i]! > 0 ? (want - walked) / len[i]! : 0;
    out.push([lerp(a[0], b[0], f), lerp(a[1], b[1], f), lerp(a[2], b[2], f)]);
  }
  return out;
}

const pill = (w: number, h: number): Pt[] => {
  const r = Math.min(w, h) / 2;
  return outline(w / 2, () => 0, (u) => h / 2 - r + Math.sqrt(Math.max(0, r * r - Math.max(0, Math.abs(u * w / 2) - (w / 2 - r)) ** 2)));
};
const slit = (w: number): Pt[] => outline(w * 0.62, () => 0, (u) => w * 0.2 * Math.max(0, 1 - u * u) ** 0.75);
const arc = (w: number, h: number): Pt[] => {
  const rx = w * 0.72;
  const arch = h * 0.38;
  return outline(rx, (u) => arch * (u * u - 0.5), (u) => w * 0.17 * Math.sqrt(Math.max(0, 1 - u * u)) * Math.hypot(1, (2 * arch * u) / rx));
};

export function eyePoints(spec: Pick<EyeSpec, "arc" | "slit" | "squint">, w: number, h: number, open: number, minThick = 0): [number, number][] {
  let wa = clamp(spec.arc, 0, 1);
  let ws = clamp(spec.slit, 0, 1);
  if (wa + ws > 1) [wa, ws] = [wa / (wa + ws), ws / (wa + ws)];
  const wp = 1 - wa - ws;
  const shapes: [number, Pt[]][] = [[wp, pill(w, h)], [wa, arc(w, h)], [ws, slit(w)]];
  const pts = Array.from({ length: N }, (_, i): Pt => {
    const p: Pt = [0, 0, 0];
    for (const [k, s] of shapes) if (k > 0) p.forEach((v, c) => (p[c] = v + k * s[i]![c]!));
    return p;
  });
  const lower = 1 - 0.6 * clamp(spec.squint, 0, 1);
  const dev = pts.map(([, y, m]) => (y > m ? (y - m) * lower : y - m));
  const half = Math.max(...dev.map(Math.abs));
  const want = Math.max(half * clamp(open, 0, 1), w * 0.11, minThick / 2);
  const k = half > 0 ? want / half : 1;
  return pts.map(([x, , m], i) => [x, m + dev[i]! * k]);
}

export function eyeOutline(spec: Pick<EyeSpec, "arc" | "slit" | "squint">, w: number, h: number, open: number, minThick = 0): string {
  const p = eyePoints(spec, w, h, open, minThick);
  const mid = (a: [number, number], b: [number, number]) => `${r2((a[0] + b[0]) / 2)} ${r2((a[1] + b[1]) / 2)}`;
  let d = `M${mid(p[N - 1]!, p[0]!)}`;
  for (let i = 0; i < N; i++) d += `Q${r2(p[i]![0])} ${r2(p[i]![1])} ${mid(p[i]!, p[(i + 1) % N]!)}`;
  return `${d}Z`;
}

export const lerpEye = (a: EyeSpec, b: EyeSpec, t: number): EyeSpec => ({
  w: lerp(a.w, b.w, t),
  h: lerp(a.h, b.h, t),
  open: lerp(a.open, b.open, t),
  arc: lerp(a.arc, b.arc, t),
  slit: lerp(a.slit, b.slit, t),
  squint: lerp(a.squint, b.squint, t),
  tilt: lerp(a.tilt, b.tilt, t),
});
