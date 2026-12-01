// 포인터 따라보기 (docs/design/tact.md, 개선안 8위): open-bot-avatar(MIT, NOTICE 13번) follow.ts를 따른 순수 함수만 둔다. 부품은 프레임마다 stepFollow를 한 번 부르고 followLook을 sampleBot의 look으로 넘긴다
import { clamp, lerp, smoothstep } from "./math";
import type { BotState } from "./types";

export interface Follow {
  x: number;
  y: number;
  /** 0 = 쉬는 모습, 1 = 포인터를 완전히 본다 */
  attention: number;
}

export const FOLLOW_REST: Follow = { x: 0, y: 0, attention: 0 };

/** 시선과 주목도의 시간 상수(초): 시선은 움직이는 포인터를 따라잡고, 주목도는 천천히 들고 난다 */
export const GAZE_TAU = 0.12;
export const ATTENTION_TAU = 0.3;
/** 반응 반경(px): 상자가 작아도 이만큼은 된다. 반경 거리에서 시선은 tanh(1) ≈ 76% */
export const MIN_REACH = 160;
/** 눈 위치(상자 비율). 쉬는 시선 pitch −4°라 눈은 가운데보다 조금 위다 */
export const EYE_ORIGIN = { x: 0.5, y: 0.48 };

type Box = { left: number; top: number; width: number; height: number };

/** 화면 좌표의 포인터 → 눈에서 본 방향(-1..1, x 오른쪽·y 아래). 대각선도 더 세지 않게 거리로 포화한다. 값이 없거나 상자가 0이면 null */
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

/** 한 프레임 다가가기(1−e^(−dt/τ), 프레임레이트와 무관). target이 null이면 쉬는 모습으로 주목도 속도에 맞춰 돌아간다 */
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

/** sampleBot에 넘길 look. 주목도를 smoothstep으로 고른 가중치라 들고 날 때 부드럽다. 다 쉬었으면 null */
export function followLook(s: Follow): { x: number; y: number; weight: number } | null {
  const weight = smoothstep(0, 1, s.attention);
  return weight > 1e-3 ? { x: s.x, y: s.y, weight } : null;
}

/** 시선 범위(도). 눈은 이 범위의 70%만 쓰고, 나머지는 몸이 조금 기울어 채운다 */
const YAW = 26;
const PITCH = 20;
const ROLL = 6;
export const EYE_SHARE = 0.7;
/** 따라보는 동안 남는 쉬는 흔들림 */
export const SWAY_LEFT = 0.3;
/** idle이 아닌 상태 포즈 위에서는 이만큼만 섞는다(상태 표정이 먼저다) */
export const STATE_WEIGHT = 0.55;
/** 몸이 기우는 정도(반지름 비율) */
const LEAN = 0.05;

type Gaze = { yaw: number; pitch: number; roll: number };

/** 상태 포즈의 시선·위치에 look을 얹는다. 쉬는 흔들림은 30%로 줄고, 눈은 범위의 70%, 몸은 조금 기운다 */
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

/** 조용히 하기(홈): 포인터가 이만큼 움직이지 않으면 숨쉬기·깜빡임만 남기고 30fps로 내린다 */
export const QUIET_AFTER_MS = 20_000;
/** 조용해지고 깨어나는 시간 상수(초): 흔들림이 한 프레임에 멈추거나 튀지 않게 */
export const QUIET_TAU = 0.8;
export const QUIET_FPS = 30;

/** 한 프레임 조용함 0..1. still은 포인터가 마지막으로 움직인 뒤 지난 ms */
export function stepQuiet(q: number, stillMs: number, dt: number): number {
  const target = stillMs >= QUIET_AFTER_MS ? 1 : 0;
  const step = Number.isFinite(dt) ? clamp(dt, 0, 0.1) : 0;
  return lerp(q, target, 1 - Math.exp(-step / QUIET_TAU));
}
