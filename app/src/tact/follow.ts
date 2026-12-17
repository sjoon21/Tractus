// Source: open-bot-avatar (MIT) packages/core/src/follow.ts
import { clamp, lerp, smoothstep } from "./math";
import type { BotState } from "./types";

export interface Follow {
  x: number;
  y: number;
  attention: number;
}

export const FOLLOW_REST: Follow = { x: 0, y: 0, attention: 0 };

export const GAZE_TAU = 0.12;
export const ATTENTION_TAU = 0.3;
export const MIN_REACH = 160;
export const EYE_ORIGIN = { x: 0.5, y: 0.48 };

type Box = { left: number; top: number; width: number; height: number };

export function pointerLook(p: { x: number; y: number } | null, box: Box): { x: number; y: number } | null {
  if (!p || !(box.width > 0 && box.height > 0)) return null;
  const reach = Math.max(box.width, box.height, MIN_REACH);
  const dx = (p.x - (box.left + box.width * EYE_ORIGIN.x)) / reach;
  const dy = (p.y - (box.top + box.height * EYE_ORIGIN.y)) / reach;
  const m = Math.hypot(dx, dy);
  if (!Number.isFinite(m)) return null;
  if (m < 1e-9) return { x: 0, y: 0 };
  const k = Math.tanh(m) / m;
  return { x: dx * k, y: dy * k };
}

export function stepFollow(s: Follow, target: { x: number; y: number } | null, dt: number): Follow {
  const t = target && Number.isFinite(target.x) && Number.isFinite(target.y) ? target : null;
  const step = Number.isFinite(dt) ? clamp(dt, 0, 0.1) : 0;
  const k = (tau: number) => 1 - Math.exp(-step / tau);
  const kg = k(t ? GAZE_TAU : ATTENTION_TAU);
  return {
    x: lerp(s.x, t ? t.x : 0, kg),
    y: lerp(s.y, t ? t.y : 0, kg),
    attention: lerp(s.attention, t ? 1 : 0, k(ATTENTION_TAU)),
  };
}

export function followLook(s: Follow): { x: number; y: number; weight: number } | null {
  const weight = smoothstep(0, 1, s.attention);
  return weight > 1e-3 ? { x: s.x, y: s.y, weight } : null;
}

const YAW = 26;
const PITCH = 20;
const ROLL = 6;
export const EYE_SHARE = 0.7;
export const SWAY_LEFT = 0.3;
export const STATE_WEIGHT = 0.55;
const LEAN = 0.05;

type Gaze = { yaw: number; pitch: number; roll: number };

export function applyLook(state: BotState, gaze: Gaze, look: { x: number; y: number; weight: number } | null | undefined): { gaze: Gaze; leanX: number; leanY: number } {
  if (!look || !Number.isFinite(look.x) || !Number.isFinite(look.y) || !(look.weight > 0)) return { gaze, leanX: 0, leanY: 0 };
  const w = clamp(look.weight, 0, 1) * (state === "idle" ? 1 : STATE_WEIGHT);
  const x = clamp(look.x, -1, 1);
  const y = clamp(look.y, -1, 1);
  const keep = lerp(1, SWAY_LEFT, w);
  return {
    gaze: {
      yaw: gaze.yaw * keep + x * YAW * EYE_SHARE * w,
      pitch: gaze.pitch * keep - y * PITCH * EYE_SHARE * w,
      roll: gaze.roll * keep + x * ROLL * EYE_SHARE * w,
    },
    leanX: x * LEAN * w,
    leanY: y * LEAN * 0.6 * w,
  };
}

export const QUIET_AFTER_MS = 20_000;
export const QUIET_TAU = 0.8;
export const QUIET_FPS = 30;

export function stepQuiet(q: number, stillMs: number, dt: number): number {
  const target = stillMs >= QUIET_AFTER_MS ? 1 : 0;
  const step = Number.isFinite(dt) ? clamp(dt, 0, 0.1) : 0;
  return lerp(q, target, 1 - Math.exp(-step / QUIET_TAU));
}
