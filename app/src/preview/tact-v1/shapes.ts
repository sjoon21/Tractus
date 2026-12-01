// 비교용 v1 고정본 (tact-lab.html): app/src/tact/shapes.ts를 83662af에서 그대로 얼렸다. 고치지 않는다
// bot-lab에서 옮김 (docs/design/tact.md)
import { TAU, lerp, r2 } from "./math";
import type { BlobShape } from "./types";

export const PROFILE_SAMPLES = 72;

export interface Point {
  x: number;
  y: number;
}

export interface Silhouette {
  radii: number[];
  rot: number;
  cx: number;
  cy: number;
  sx: number;
  sy: number;
}

const ANGLES = Array.from({ length: PROFILE_SAMPLES }, (_, i) => (i / PROFILE_SAMPLES) * TAU);
const COS = ANGLES.map(Math.cos);
const SIN = ANGLES.map(Math.sin);

/**
 * Generates radial distances r(theta) for simple slime/blob silhouettes.
 * Angle 0 = right (+x), PI/2 = down (+y), -PI/2 = up (-y).
 */
export function baseProfile(shape: BlobShape): number[] {
  return ANGLES.map((theta) => {
    const c = Math.cos(theta);
    const s = Math.sin(theta);
    switch (shape) {
      case "round":
        return 1;
      case "soft-drop": {
        // Slightly tapered top dome (s < 0), wider cozy slime base (s > 0)
        const baseBulge = 0.085 * s;
        const shoulder = -0.045 * Math.cos(2 * theta);
        const flatBottom = s > 0 ? 0.03 * (1 - c * c) : 0;
        return 0.96 + baseBulge + shoulder + flatBottom;
      }
      case "squircle": {
        const p = 2.6;
        return Math.pow(Math.pow(Math.abs(c), p) + Math.pow(Math.abs(s), p), -1 / p) * 0.95;
      }
      case "pebble": {
        return (
          0.96 +
          0.07 * s +
          0.045 * Math.cos(2 * theta - 0.35) -
          0.025 * Math.sin(3 * theta)
        );
      }
    }
  });
}

export function makeSilhouette(
  radii: number[],
  pose: Partial<Omit<Silhouette, "radii">> = {},
): Silhouette {
  return {
    radii,
    rot: pose.rot ?? 0,
    cx: pose.cx ?? 0,
    cy: pose.cy ?? 0,
    sx: pose.sx ?? 1,
    sy: pose.sy ?? 1,
  };
}

export function blendSilhouette(a: Silhouette, b: Silhouette, t: number): Silhouette {
  const radii = new Array<number>(PROFILE_SAMPLES);
  for (let i = 0; i < PROFILE_SAMPLES; i++) {
    radii[i] = lerp(a.radii[i] ?? 1, b.radii[i] ?? 1, t);
  }
  let dRot = b.rot - a.rot;
  while (dRot > Math.PI) dRot -= TAU;
  while (dRot < -Math.PI) dRot += TAU;
  return {
    radii,
    rot: a.rot + dRot * t,
    cx: lerp(a.cx, b.cx, t),
    cy: lerp(a.cy, b.cy, t),
    sx: lerp(a.sx, b.sx, t),
    sy: lerp(a.sy, b.sy, t),
  };
}

/** Adds harmonic organic wobble onto a radial profile. */
export function applyWave(
  radii: number[],
  t: number,
  amp: number,
  lobes: number,
  phase = 0,
): number[] {
  if (amp === 0) return radii;
  return radii.map((r, i) => {
    const theta = ANGLES[i]!;
    return r + amp * Math.sin(lobes * theta + t + phase);
  });
}

export function projectSilhouette(s: Silhouette, scale: number): Point[] {
  const cr = Math.cos(s.rot);
  const sr = Math.sin(s.rot);
  const pts = new Array<Point>(PROFILE_SAMPLES);
  for (let i = 0; i < PROFILE_SAMPLES; i++) {
    const r = s.radii[i] ?? 1;
    const x = r * COS[i]!;
    const y = r * SIN[i]!;
    const rx = x * cr - y * sr;
    const ry = x * sr + y * cr;
    pts[i] = {
      x: (rx * s.sx + s.cx) * scale,
      y: (ry * s.sy + s.cy) * scale,
    };
  }
  return pts;
}

/** Converts closed point loop into smooth Catmull-Rom cubic Bezier SVG path. */
export function closedPath(pts: Point[], tension = 1 / 6): string {
  const n = pts.length;
  if (n < 3) return "";
  const first = pts[0]!;
  let d = `M${r2(first.x)} ${r2(first.y)}`;
  for (let i = 0; i < n; i++) {
    const p0 = pts[(i - 1 + n) % n]!;
    const p1 = pts[i]!;
    const p2 = pts[(i + 1) % n]!;
    const p3 = pts[(i + 2) % n]!;
    const c1x = p1.x + (p2.x - p0.x) * tension;
    const c1y = p1.y + (p2.y - p0.y) * tension;
    const c2x = p2.x - (p3.x - p1.x) * tension;
    const c2y = p2.y - (p3.y - p1.y) * tension;
    d += `C${r2(c1x)} ${r2(c1y)} ${r2(c2x)} ${r2(c2y)} ${r2(p2.x)} ${r2(p2.y)}`;
  }
  return `${d}Z`;
}
