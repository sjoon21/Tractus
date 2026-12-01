// 비교용 v1 고정본 (tact-lab.html): app/src/tact/eyes.ts를 83662af에서 그대로 얼렸다. 고치지 않는다
// bot-lab에서 옮김 (docs/design/tact.md)
import { createRng, lerp, r2 } from "./math";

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
  /** >0 curves into happy "^" arc */
  happy: number;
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

/** Deterministic blink schedule (pure function of t). */
const BLINK_RNG = createRng(0x74726163);
const BLINKS: number[] = (() => {
  const out: number[] = [];
  let t = 1.1;
  while (t < 600) {
    out.push(t);
    t += 2.1 + BLINK_RNG() * 2.5;
    if (BLINK_RNG() < 0.2) {
      out.push(t);
      t += 0.23;
    }
  }
  return out;
})();

const BLINK_DUR = 0.17;

export function blinkOpen(t: number): number {
  const wrapped = ((t % 600) + 600) % 600;
  for (let i = 0; i < BLINKS.length; i++) {
    const start = BLINKS[i]!;
    if (wrapped < start) break;
    const k = (wrapped - start) / BLINK_DUR;
    if (k >= 0 && k <= 1) {
      return k < 0.45 ? 1 - k / 0.45 : (k - 0.45) / 0.55;
    }
  }
  return 1;
}

/** Renders a capsule or happy curved arc eye path centered at (0, 0). */
export function eyePath(w: number, h: number, open: number, happy: number): string {
  const effH = Math.max(w * 0.22, h * open);
  if (happy > 0.35) {
    // Happy curved "^" crescent arc
    const rx = w * 0.72;
    const arch = h * 0.38 * happy;
    const thick = w * 0.34;
    return [
      `M${r2(-rx)} ${r2(thick * 0.35)}`,
      `Q0 ${r2(-arch - thick)} ${r2(rx)} ${r2(thick * 0.35)}`,
      `Q${r2(rx * 0.92)} ${r2(thick * 0.85)} ${r2(rx * 0.68)} ${r2(thick * 0.65)}`,
      `Q0 ${r2(-arch + thick * 0.45)} ${r2(-rx * 0.68)} ${r2(thick * 0.65)}`,
      `Q${r2(-rx * 0.92)} ${r2(thick * 0.85)} ${r2(-rx)} ${r2(thick * 0.35)}Z`,
    ].join("");
  }

  const rw = w / 2;
  const rh = effH / 2;
  const r = Math.min(rw, rh);
  const straight = Math.max(0, rh - r);
  if (straight < 0.01) {
    // Pill / horizontal ellipse when squinting or blinking
    const k = 0.55228;
    return [
      `M${r2(-rw)} 0`,
      `C${r2(-rw)} ${r2(-rh * k)} ${r2(-rw * k)} ${r2(-rh)} 0 ${r2(-rh)}`,
      `C${r2(rw * k)} ${r2(-rh)} ${r2(rw)} ${r2(-rh * k)} ${r2(rw)} 0`,
      `C${r2(rw)} ${r2(rh * k)} ${r2(rw * k)} ${r2(rh)} 0 ${r2(rh)}`,
      `C${r2(-rw * k)} ${r2(rh)} ${r2(-rw)} ${r2(rh * k)} ${r2(-rw)} 0Z`,
    ].join("");
  }
  const k = 0.55228 * r;
  return [
    `M${r2(-r)} ${r2(-straight)}`,
    `C${r2(-r)} ${r2(-straight - k)} ${r2(-k)} ${r2(-rh)} 0 ${r2(-rh)}`,
    `C${r2(k)} ${r2(-rh)} ${r2(r)} ${r2(-straight - k)} ${r2(r)} ${r2(-straight)}`,
    `L${r2(r)} ${r2(straight)}`,
    `C${r2(r)} ${r2(straight + k)} ${r2(k)} ${r2(rh)} 0 ${r2(rh)}`,
    `C${r2(-k)} ${r2(rh)} ${r2(-r)} ${r2(straight + k)} ${r2(-r)} ${r2(straight)}Z`,
  ].join("");
}

export const lerpEye = (a: EyeSpec, b: EyeSpec, t: number): EyeSpec => ({
  w: lerp(a.w, b.w, t),
  h: lerp(a.h, b.h, t),
  open: lerp(a.open, b.open, t),
  happy: lerp(a.happy, b.happy, t),
  tilt: lerp(a.tilt, b.tilt, t),
});
