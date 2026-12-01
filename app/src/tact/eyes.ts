// bot-lab에서 옮김 (docs/design/tact.md)
import { clamp, lerp, noise, r2 } from "./math";

export interface HeadGaze {
  yaw: number;
  pitch: number;
  roll: number;
}

export interface EyeSpec {
  w: number;
  h: number;
  /** 1 = fully open, 0 = closed */
  open: number;
  /** 0..1 기쁜 반원(^) 쪽으로 */
  arc: number;
  /** 0..1 가는 틈(집중) 쪽으로 */
  slit: number;
  /** 0..1 아래 눈꺼풀을 올려 찡그림(두 눈이 따로 갖는다) */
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

/** Pseudo-3D spherical tangent projection for the two eyes. */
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

/** seed마다 다른 시계 위상(초). 부품은 시계를 여기서 시작하고, 깜빡임 칸도 여기에 맞춘다(그래서 시작 순간에는 감지 않는다) */
export const seedPhase = (seed: number): number => noise(seed, -1) * 10;

const BLINK_CELL = 4.2;
const BLINK_DUR = 0.18;
const DOUBLE_GAP = 0.3;

/**
 * 눈꺼풀(1 = 뜸, 0 = 감음). 4.2/rate초 칸마다 한 번, 칸 안의 자리는 seed로 정한다.
 * 0.18초 중 45%는 감고 55%는 뜬다. 20%는 0.3초 뒤에 한 번 더 깜빡인다. 칸 앞 0.5초에는 깜빡이지 않는다
 */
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

// 눈 모양: 알약·기쁜 반원·가는 틈을 같은 40점(위 가운데에서 시계 방향, 길이로 다시 샘플링)으로 만들어
// 점마다 섞는다. 그래서 어떤 표정 사이도 바꿔치기 없이 이어진다(개선안 2위)
const N = 40;
const DENSE = 48;
type Pt = [x: number, y: number, mid: number];

/** 가로 반폭 rx, 가운데 선 mid(u), 위아래 반두께 hw(u)(u = x/rx)로 정한 닫힌 모양을 길이 기준 N점으로 */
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
  // 가파른 끝에서도 띠가 가늘어지지 않게 기울기만큼 세로 두께를 늘린다
  return outline(rx, (u) => arch * (u * u - 0.5), (u) => w * 0.17 * Math.sqrt(Math.max(0, 1 - u * u)) * Math.hypot(1, (2 * arch * u) / rx));
};

/**
 * 눈 윤곽 N점(눈 가운데가 원점). 모양은 arc·slit 비율로 섞고(나머지는 알약), 두께는 가운데 선에서 잰다.
 * squint는 아래 눈꺼풀을 올리고, open(깜빡임 포함)은 가운데 선 쪽으로 감는다. 두께는 minThick(뷰박스 단위)·w*0.22보다 얇아지지 않는다.
 */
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

/** 점들을 이웃 중점을 잇는 Q 곡선으로 닫는다(점 수가 같아 path 구조가 표정마다 같다) */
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
