// bot-lab에서 옮김 (docs/design/tact.md)
import { blinkAt, eyeOutline, lerpEye, projectEyes, seedPhase, type EyeSpec, type HeadGaze } from "./eyes";
import { applyLook } from "./follow";
import { TAU, clamp, easeOutCubic, lerp, loopNoise, noise, r2, smoothstep } from "./math";
import {
  PROFILE_SAMPLES,
  applyWave,
  baseProfile,
  blendSilhouette,
  closedPath,
  makeSilhouette,
  projectSilhouette,
  type Silhouette,
} from "./shapes";
import {
  DEFAULT_STYLE,
  type BlobShape,
  type BotFrame,
  type BotState,
  type DecorDot,
  type DecorRing,
  type MetaballOrb,
  type SampleOptions,
} from "./types";

/** 한 순간의 합성 포즈. 섞는 도중에 상태가 또 바뀌면 이것을 얼려 다음 섞기의 출발점으로 쓴다 */
export interface StatePose {
  sil: Silhouette;
  offX: number;
  offY: number;
  gaze: HeadGaze;
  split: number;
  eyes: [EyeSpec, EyeSpec];
  dots: DecorDot[];
  rings: DecorRing[];
  auraOpacity: number;
  allowBlink: boolean;
  /** 메타볼: 몸 중심 기준, 몸 반지름 단위 */
  orbs: MetaballOrb[];
  /** 전환이 강제로 감긴 눈꺼풀 상한(1 = 강제 없음) */
  lid: number;
}

/** 크기별 단계: 작음 ≤20px(몸·눈·깜빡임만), 보통 24–64px, 큼 ≥96px */
export type Lod = "small" | "medium" | "large";
export const lodFor = (size: number): Lod => (size <= 20 ? "small" : size >= 96 ? "large" : "medium");
export const LOD_FPS: Record<Lod, number> = { small: 30, medium: 30, large: 60 };
/** 작은 단계의 눈 배율. 메타볼·점이 빠진 자리를 눈이 대신 말하고, 어떤 상태에서도 몸 밖으로 나가지 않는다(lod.test.ts) */
export const SMALL_EYE_BOOST = 1.35;

/** 상태 전환 섞기 길이(초) */
export const BLEND_SEC = 0.42;

export interface Palette {
  fill: string;
  eyeFill: string;
  warn: string;
  glowStart: string;
  glowEnd: string;
}

export interface SvgLayerIds {
  ringGradId: string;
  glossGradId: string;
  gooFilterId: string;
}

const BASE_EYE: EyeSpec = { w: 0.165, h: 0.34, open: 1, arc: 0, slit: 0, squint: 0, tilt: 0 };

/** 작은 크기(16~20px)에서도 눈이 사라지지 않게 지키는 최소 두께(px) */
const MIN_EYE_PX = 1.2;

/** 상태별 깜빡임 빠르기(생각할 때는 느리게, 쓸 때는 빠르게) */
const BLINK_RATE: Partial<Record<BotState, number>> = { thinking: 0.7, writing: 1.3 };

const WANDER_CELL = 1.9;
const SACCADE = 0.16;

/** idle 시선 배회: 1.9초마다 새 목표(40%는 정면), 0.16초 만에 옮긴다. 칸은 seed 위상에 맞춘다 */
function wander(seed: number, t: number): { yaw: number; pitch: number } {
  const u = t - seedPhase(seed);
  const c = Math.floor(u / WANDER_CELL);
  const target = (k: number): [number, number] =>
    noise(seed + 2, k) < 0.4 ? [0, 0] : [(noise(seed + 3, k) * 2 - 1) * 7, (noise(seed + 4, k) * 2 - 1) * 3];
  const [a, b] = [target(c - 1), target(c)];
  const f = smoothstep(0, SACCADE, u - c * WANDER_CELL);
  return { yaw: lerp(a[0], b[0], f), pitch: lerp(a[1], b[1], f) };
}

const HOP_AIR = 0.36;
const HOP_H = 0.14;
const HOP_DELAY = 0.12;

/** done의 한 번 깡충(상태에 들어간 뒤 age초): 높이(위가 +), 늘어남·찌그러짐(sy−1), 착지 뒤 시각 */
export function hop(age: number): { lift: number; stretch: number; land: number } {
  // 섞기(0.42초)가 반쯤 지난 뒤 뛰어야 높이가 묽어지지 않는다
  age -= HOP_DELAY;
  if (!(age < HOP_AIR + 1.2)) return { lift: 0, stretch: 0, land: Infinity };
  if (age < 0) return { lift: 0, stretch: 0, land: -1 };
  if (age < HOP_AIR) {
    const u = age / HOP_AIR;
    // 공중에서는 빠를 때(뜰 때·내릴 때) 늘어나고 꼭대기와 땅에서는 0이다
    return { lift: 4 * HOP_H * u * (1 - u), stretch: 0.05 * Math.sin(TAU * u) ** 2, land: -1 };
  }
  const d = age - HOP_AIR;
  // 착지 0.12초에 sy −9%가 되는 감쇠 진동, 1.2초 안에 멈춘다
  const sq = -0.145 * Math.exp(-4 * d) * Math.sin((Math.PI * d) / 0.24) * (1 - smoothstep(0.8, 1.2, d));
  return { lift: 0, stretch: sq, land: d };
}

const POKE_SEC = 0.6;

/** 눌렀을 때 한 번 통 튀는 높이(몸 반지름 단위): sin² 한 봉우리, 0.6초 뒤 0 */
export function poke(age: number | undefined): number {
  if (age === undefined || !(age >= 0 && age < POKE_SEC)) return 0;
  return 0.07 * Math.sin((Math.PI * age) / POKE_SEC) ** 2;
}

// 섞기(0.42초)가 거의 끝나고 가운데 깜빡임(0.11–0.31초)이 지난 뒤 움찔해야 묽어지지도 가려지지도 않고, 섞는 시선 이동과 겹쳐 튀지도 않는다
const FLINCH_DELAY = 0.36;

/** error의 한 번 움찔: 들어간 뒤 0.43초에 가장 크게 물러섰다가 돌아온다 */
export function flinch(age: number): number {
  const x = (age - FLINCH_DELAY) / 0.07;
  // x²·e^(2−2x): 0에서 속도 0으로 출발해 섞기가 끝난 뒤에도 한 프레임에 튀지 않는다
  return x >= 0 && x < 20 ? x * x * Math.exp(2 - 2 * x) * 0.07 : 0;
}

function buildBase(
  state: BotState,
  shape: BlobShape,
  t: number,
  wobble: number,
  reducedMotion: boolean,
  seed: number,
  age: number,
  quiet = 0,
): Omit<StatePose, "orbs" | "lid"> {
  const mt = reducedMotion ? 0 : t;
  const w = reducedMotion ? 0 : wobble;
  // 조용할 때 남는 움직임(숨쉬기는 w 그대로)
  const sway = w * (1 - clamp(quiet, 0, 1));
  const prof = baseProfile(shape);

  switch (state) {
    case "idle": {
      // 생기는 몸이 아니라 눈에서: 부피를 지키는 숨(세로 +1.2%·가로 −0.8%), 아주 작은 들썩임, 시선 배회.
      // 흔들림 주기(yaw 6.1·pitch 4.7·roll 5.3·lift 3.4초 + 짝)는 서로 나누어떨어지지 않아 반복이 보이지 않는다
      const breath = Math.sin((TAU * mt) / 3.9);
      const look = wander(seed, mt);
      const radii = applyWave(prof, mt * 1.6, 0.01 * w, 3);
      return {
        sil: makeSilhouette(radii, { sx: 1 - 0.008 * breath * w, sy: 1 + 0.012 * breath * w }),
        offX: 0,
        offY: loopNoise(mt, [3.4, 7.9], seed + 7) * 0.01 * sway,
        gaze: {
          yaw: (look.yaw + loopNoise(mt, [6.1, 9.7], seed + 5) * 2) * sway,
          pitch: -4 + (look.pitch + loopNoise(mt, [4.7, 7.3], seed + 6) * 1.5) * sway,
          roll: loopNoise(mt, [5.3, 8.9], seed + 8) * 1.5 * sway,
        },
        split: 16.5,
        eyes: [{ ...BASE_EYE }, { ...BASE_EYE }],
        dots: [],
        rings: [],
        auraOpacity: 0.25,
        allowBlink: true,
      };
    }

    case "retrieve": {
      const scan = Math.sin(mt * 2.4);
      const pulse = (mt * 0.85) % 1;
      const radii = applyWave(prof, mt * 3.0, 0.018 * w, 2, 0.5);
      return {
        sil: makeSilhouette(radii, {
          rot: scan * 0.07 * w,
          sx: 1 + 0.02 * Math.cos(mt * 3) * w,
          sy: 1 - 0.018 * Math.cos(mt * 3) * w,
        }),
        offX: scan * 0.05 * w,
        offY: Math.sin(mt * 4.8) * 0.025 * w,
        gaze: {
          yaw: scan * 22 * w,
          pitch: -2 + Math.cos(mt * 1.8) * 6 * w,
          roll: scan * 5 * w,
        },
        split: 15.8,
        eyes: [
          { ...BASE_EYE, h: 0.36, open: 0.95, slit: 0.2 },
          { ...BASE_EYE, h: 0.36, open: 0.95, slit: 0.2 },
        ],
        dots: [],
        rings: reducedMotion
          ? [{ cx: 0, cy: 0, r: 1.24, strokeWidth: 2.2, opacity: 0.35, dash: "8 6" }]
          : [
              {
                cx: 0,
                cy: 0,
                r: 1.05 + pulse * 0.42,
                strokeWidth: 2.4,
                opacity: (1 - pulse) * 0.55,
              },
            ],
        auraOpacity: 0.55,
        allowBlink: true,
      };
    }

    case "thinking": {
      const squash = Math.sin(mt * 3.4);
      const sx = 1 + 0.065 * squash * w;
      const sy = 1 - 0.06 * squash * w;
      const radii = applyWave(prof, mt * 3.6, 0.022 * w, 3);
      return {
        sil: makeSilhouette(radii, { sx, sy }),
        offX: 0,
        offY: Math.abs(Math.sin(mt * 1.7)) * -0.05 * w,
        gaze: {
          yaw: -8 + Math.sin(mt * 1.3) * 10 * w,
          pitch: 12 + Math.cos(mt * 1.9) * 5 * w,
          // 고개 기울기는 표정이라 동작 줄이기에서도 남긴다
          roll: -5,
        },
        split: 16.0,
        // 두 눈을 다르게 찡그린다
        eyes: [
          { ...BASE_EYE, h: 0.3, open: 0.85, squint: 0.22, tilt: -4 },
          { ...BASE_EYE, h: 0.3, open: 0.85, squint: 0.32 + Math.sin(mt * 1.7) * 0.06 * w, tilt: 4 },
        ],
        // Rising metaballs act as organic thinking droplets
        dots: [],
        rings: [],
        auraOpacity: 0.75,
        allowBlink: true,
      };
    }

    case "writing": {
      const beat = Math.sin(mt * 5.2);
      const sx = 1 - 0.045 * beat * w;
      const sy = 1 + 0.05 * beat * w;
      const radii = applyWave(prof, mt * 4.2, 0.028 * w, 4);
      const sparkleAngle = mt * 2.1;
      const dots: DecorDot[] = [0, 1].map((i) => {
        const a = sparkleAngle + i * Math.PI;
        const dist = 1.24 + 0.05 * Math.sin(mt * 4 + i);
        return {
          x: Math.cos(a) * dist,
          y: Math.sin(a) * dist * 0.72 - 0.12,
          r: i === 0 ? 0.08 : 0.06,
          opacity: 0.85,
          accent: true,
        };
      });
      return {
        sil: makeSilhouette(radii, { sx, sy, rot: Math.sin(mt * 2.6) * 0.05 * w }),
        offX: Math.sin(mt * 2.6) * 0.03 * w,
        offY: -Math.abs(beat) * 0.055 * w,
        gaze: {
          yaw: Math.sin(mt * 4.2) * 12 * w,
          // 0.6초마다 아래쪽(쓰는 줄)을 훑는다
          pitch: -7 - Math.sin((mt * Math.PI) / 0.6) ** 2 * 5 * w,
          roll: Math.sin(mt * 2.6) * 4 * w,
        },
        split: 16.5,
        eyes: [
          { ...BASE_EYE, w: 0.175, h: 0.35, open: 1, slit: 0.4 },
          { ...BASE_EYE, w: 0.175, h: 0.35, open: 1, slit: 0.4 },
        ],
        dots,
        rings: [{ cx: 0, cy: 0, r: 1.18, strokeWidth: 2, opacity: 0.42 }],
        auraOpacity: 1,
        allowBlink: true,
      };
    }

    case "done": {
      // 들어갈 때 한 번만 깡충 뛰고 바닥을 기준으로 착지한 뒤, idle보다 1.25배 느리게 쉰다
      const h = hop(age);
      const breath = Math.sin((TAU * mt) / (3.9 * 1.25)) * w;
      const sy = 1 + h.stretch + 0.012 * breath;
      const sx = 1 - h.stretch * 0.78 - 0.008 * breath;
      const bottom = prof[PROFILE_SAMPLES / 4]!;
      const ring = h.land >= 0 && h.land < 0.6 ? h.land / 0.6 : -1;
      return {
        sil: makeSilhouette(applyWave(prof, mt * 1.6, 0.01 * w, 3), { sx, sy }),
        offX: 0,
        offY: -h.lift + (1 - sy) * bottom,
        gaze: { yaw: 0, pitch: 8, roll: 0 },
        split: 17.5,
        eyes: [
          { ...BASE_EYE, w: 0.19, h: 0.32, open: 1, arc: 1 },
          { ...BASE_EYE, w: 0.19, h: 0.32, open: 1, arc: 1 },
        ],
        dots: [
          { x: -0.98, y: -0.95, r: 0.065, opacity: 0.85, accent: true },
          { x: 1.02, y: -0.82, r: 0.055, opacity: 0.75, accent: true },
        ],
        // 착지할 때 한 번 퍼지는 링
        rings: ring < 0 ? [] : [{ cx: 0, cy: 0, r: 1.1 + easeOutCubic(ring) * 0.35, strokeWidth: 2.2, opacity: 0.5 * Math.sin(Math.PI * ring) }],
        auraOpacity: 0.85,
        allowBlink: false,
      };
    }

    case "error": {
      // 한 번 움찔한 뒤 가만히 있다(깜빡임만 남는다)
      return {
        sil: makeSilhouette(prof, {
          sx: 1.04,
          sy: 0.93,
          rot: -0.07,
        }),
        offX: -flinch(age),
        offY: 0.05,
        gaze: { yaw: -6, pitch: -8, roll: -12 },
        split: 16.0,
        eyes: [
          // 가로세로비를 1.7 넘게 두어야 처진 기울기가 읽힌다
          { ...BASE_EYE, w: 0.2, h: 0.24, open: 0.45, tilt: 14 },
          { ...BASE_EYE, w: 0.2, h: 0.24, open: 0.45, tilt: -14 },
        ],
        dots: [{ x: 0.85, y: -0.98, r: 0.11, opacity: 0.95, accent: false }],
        rings: [],
        auraOpacity: 0.15,
        allowBlink: true,
      };
    }
  }
}

function blendPose(a: StatePose, b: StatePose, t: number): StatePose {
  const out = 1 - t;
  return {
    sil: blendSilhouette(a.sil, b.sil, t),
    offX: lerp(a.offX, b.offX, t),
    offY: lerp(a.offY, b.offY, t),
    gaze: {
      yaw: lerp(a.gaze.yaw, b.gaze.yaw, t),
      pitch: lerp(a.gaze.pitch, b.gaze.pitch, t),
      roll: lerp(a.gaze.roll, b.gaze.roll, t),
    },
    split: lerp(a.split, b.split, t),
    eyes: [lerpEye(a.eyes[0], b.eyes[0], t), lerpEye(a.eyes[1], b.eyes[1], t)],
    dots: [
      ...a.dots.map((d) => ({ ...d, opacity: d.opacity * out })),
      ...b.dots.map((d) => ({ ...d, opacity: d.opacity * t })),
    ].filter((d) => d.opacity > 0.02),
    rings: [
      ...a.rings.map((r) => ({ ...r, opacity: r.opacity * out })),
      ...b.rings.map((r) => ({ ...r, opacity: r.opacity * t })),
    ].filter((r) => r.opacity > 0.02),
    auraOpacity: lerp(a.auraOpacity, b.auraOpacity, t),
    allowBlink: t < 0.5 ? a.allowBlink : b.allowBlink,
    orbs: [...a.orbs.map((o) => ({ ...o, r: o.r * out })), ...b.orbs.map((o) => ({ ...o, r: o.r * t }))].filter((o) => o.r > 0.015),
    lid: lerp(a.lid, b.lid, t),
  };
}

function buildPose(state: BotState, shape: BlobShape, t: number, wobble: number, reduced: boolean, seed: number, age = Infinity, quiet = 0): StatePose {
  // 동작 줄이기에서는 사건이 없다: 늘 다 지나간 뒤의 모습
  const a = reduced ? Infinity : age;
  return { ...buildBase(state, shape, t, wobble, reduced, seed, a, quiet), orbs: buildOrbs(state, t, wobble, reduced, a), lid: 1 };
}

// 눈 모양이 크게 바뀌는 전환(→done·error·thinking과 그 반대)은 섞는 중간에 0.2초 깜빡여 가린다. 가는 틈(slit)은 작은 변화라 세지 않는다
function bigEyeChange(a: StatePose, b: StatePose): boolean {
  return [0, 1].some((i) => {
    const x = a.eyes[i]!;
    const y = b.eyes[i]!;
    return Math.abs(x.h - y.h) / 0.34 + Math.abs(x.open - y.open) + Math.abs(x.arc - y.arc) + Math.abs(x.squint - y.squint) + Math.abs(x.tilt - y.tilt) / 14 > 0.3;
  });
}

function blinkIn(blend: number): number {
  const u = (blend * BLEND_SEC - (BLEND_SEC - 0.2) / 2) / 0.2;
  if (u <= 0 || u >= 1) return 1;
  return u < 0.45 ? 1 - u / 0.45 : (u - 0.45) / 0.55;
}

/** `prevStateAge`: 앞 상태가 시작된 뒤 지난 초(섞는 동안 앞 상태의 사건을 이어 그린다) */
type PoseOptions = SampleOptions & { from?: StatePose; prevStateAge?: number };

/**
 * 상태 포즈를 섞은 결과(look 적용 전). `from`이 있으면 `prevState` 대신 그 얼린 포즈에서 섞는다.
 * `blend`는 0..1 진행이고 smoothstep으로 고른다(튀는 효과는 상태 안의 일이다).
 */
export function samplePose(opts: PoseOptions): StatePose {
  const style = { ...DEFAULT_STYLE, ...opts.style };
  const reduced = Boolean(opts.reducedMotion);
  const seed = opts.seed ?? 0;
  const target = buildPose(opts.state, style.shape, opts.time, style.wobble, reduced, seed, opts.stateAge, opts.quiet);
  const blend = opts.blend ?? 1;
  const source = opts.from ?? (opts.prevState && opts.prevState !== opts.state ? buildPose(opts.prevState, style.shape, opts.time, style.wobble, reduced, seed, opts.prevStateAge, opts.quiet) : undefined);
  if (!source || blend >= 1) return target;
  const pose = blendPose(source, target, smoothstep(0, 1, blend));
  if (!reduced && bigEyeChange(source, target)) pose.lid = Math.min(pose.lid, blinkIn(blend));
  return pose;
}

/** 전환 추적: 지금 상태, 앞 상태, 섞기 시작 시각(초)과 앞 상태가 시작된 시각, 섞는 도중에 바뀌었으면 얼린 출발 포즈 */
export interface Track {
  state: BotState;
  prev: BotState;
  at: number;
  prevAt: number;
  from?: StatePose;
}

// 처음 그린 상태는 이미 지나간 것으로 본다(사건 없이 쉬는 모습)
export const startTrack = (state: BotState): Track => ({ state, prev: state, at: -Infinity, prevAt: -Infinity });

export const trackOptions = (tr: Track, time: number): Pick<PoseOptions, "state" | "prevState" | "blend" | "from" | "stateAge" | "prevStateAge"> => {
  const blend = clamp((time - tr.at) / BLEND_SEC, 0, 1);
  const stateAge = time - tr.at;
  return blend < 1 ? { state: tr.state, prevState: tr.prev, blend, from: tr.from, stateAge, prevStateAge: time - tr.prevAt } : { state: tr.state, stateAge };
};

/** 상태를 바꾼다. 섞는 도중이면 지금 보이는 합성 포즈를 얼려 출발점으로 삼아, 화면이 앞 상태의 완성 모습으로 튀지 않게 한다 */
export function retarget(tr: Track, next: BotState, time: number, base: Omit<SampleOptions, "state" | "time"> = {}): Track {
  if (next === tr.state) return tr;
  const o = trackOptions(tr, time);
  const from = o.blend === undefined ? undefined : samplePose({ ...base, ...o, time });
  return { state: next, prev: tr.state, at: time, prevAt: tr.at, from };
}

function buildOrbs(state: BotState, t: number, wobble: number, reduced: boolean, age: number): MetaballOrb[] {
  const mt = reduced ? 0 : t;
  const w = reduced ? 0 : wobble;

  const orbs: { dx: number; dy: number; r: number }[] = [];
  if (state === "idle") {
    for (let i = 0; i < 2; i++) {
      // 몸 안쪽에서 천천히(예전 궤도는 큰 화면에서 둥둥 떠 보였다)
      const a = mt * 0.45 + i * Math.PI;
      const dist = (0.6 + 0.08 * Math.sin(mt * 0.9 + i * 2)) * w;
      orbs.push({ dx: Math.cos(a) * dist, dy: Math.sin(a) * dist * 0.7, r: 0.24 });
    }
  } else if (state === "retrieve") {
    for (let i = 0; i < 4; i++) {
      const a = mt * 1.7 + (i * TAU) / 4;
      const dist = 0.85 + 0.28 * Math.sin(mt * 3.1 + i) * w;
      orbs.push({ dx: Math.cos(a) * dist, dy: Math.sin(a) * dist * 0.85, r: 0.22 });
    }
  } else if (state === "thinking") {
    for (let i = 0; i < 3; i++) {
      const cycle = (mt * 0.7 + i * 0.33) % 1;
      const rise = Math.sin(cycle * Math.PI) * 0.65 * w;
      orbs.push({
        dx: -0.35 + i * 0.35 + Math.sin(mt * 2 + i) * 0.08 * w,
        dy: -0.68 - rise,
        r: 0.21 * (1 - cycle * 0.35),
      });
    }
  } else if (state === "writing") {
    for (let i = 0; i < 5; i++) {
      const a = mt * 2.6 + (i * TAU) / 5;
      const dist = 0.82 + 0.24 * Math.cos(mt * 4.0 + i * 1.3) * w;
      orbs.push({ dx: Math.cos(a) * dist, dy: Math.sin(a) * dist, r: 0.2 });
    }
  } else if (state === "done") {
    // 착지할 때 한 번 튀어 나갔다 돌아온다
    const land = hop(age).land;
    const burst = land >= 0 && land < 0.5 ? Math.sin((land / 0.5) * Math.PI) * 0.32 * w : 0;
    for (let i = 0; i < 3; i++) {
      const a = -Math.PI / 2 + (i - 1) * 0.9;
      orbs.push({ dx: Math.cos(a) * (0.72 + burst), dy: Math.sin(a) * (0.72 + burst), r: 0.2 });
    }
  } else {
    orbs.push({ dx: -0.58, dy: 0.68, r: 0.23 });
    orbs.push({ dx: 0.58, dy: 0.72, r: 0.21 });
  }

  return orbs.map((o) => ({ x: o.dx, y: o.dy, r: o.r }));
}

/** Samples a deterministic metaball slime frame for a given state and timestamp. */
export function sampleBot(opts: PoseOptions): BotFrame {
  const style = { ...DEFAULT_STYLE, ...opts.style };
  const scale = opts.scale ?? 56;
  const reduced = Boolean(opts.reducedMotion);
  const pose = samplePose(opts);

  // 포인터 따라보기(follow.ts): 동작 줄이기에서는 쓰지 않는다. 몸이 기운 만큼 몸·눈·장식이 함께 옮겨 간다
  const looked = applyLook(opts.state, pose.gaze, reduced ? null : opts.look);
  const gaze: HeadGaze = looked.gaze;
  pose.offX += looked.leanX;
  pose.offY += looked.leanY - (reduced ? 0 : poke(opts.pokeAge));

  const offX = pose.sil.cx + pose.offX;
  const offY = pose.sil.cy + pose.offY;
  const shiftedSil: Silhouette = {
    ...pose.sil,
    cx: offX,
    cy: offY,
  };
  const bodyPts = projectSilhouette(shiftedSil, scale);
  const bodyPath = closedPath(bodyPts);

  const eyeCenters = projectEyes(gaze, scale * 0.92, pose.split * style.eyeGap);
  const lid = reduced ? 1 : Math.min(pose.allowBlink ? blinkAt(opts.seed ?? 0, opts.time, BLINK_RATE[opts.state]) : 1, pose.lid);
  const minThick = opts.size ? (MIN_EYE_PX * 200) / opts.size : 0;

  const eyes = eyeCenters.map((ep, i) => {
    const spec = pose.eyes[i]!;
    const depthAlpha = clamp((ep.depth - 0.15) * 2.5, 0, 1);
    const w = spec.w * scale * style.eyeScale;
    const h = spec.h * scale * style.eyeScale;
    const d = eyeOutline(spec, w, h, spec.open * lid, minThick);
    const cx = ep.x + pose.offX * scale;
    const cy = ep.y + pose.offY * scale;
    const rot = (spec.tilt * Math.PI) / 180;
    const cr = Math.cos(rot);
    const sr = Math.sin(rot);
    const a = ep.a * cr + ep.c * sr;
    const b = ep.b * cr + ep.d * sr;
    const c = -ep.a * sr + ep.c * cr;
    const dd = -ep.b * sr + ep.d * cr;
    const matrix = `matrix(${r2(a)} ${r2(b)} ${r2(c)} ${r2(dd)} ${r2(cx)} ${r2(cy)})`;
    return { d, matrix, alpha: depthAlpha };
  });

  const dots = pose.dots.map((d) => ({
    x: r2((d.x + pose.offX) * scale),
    y: r2((d.y + pose.offY) * scale),
    r: r2(d.r * scale),
    opacity: r2(d.opacity),
    accent: d.accent,
  }));

  const rings = pose.rings.map((ring) => ({
    cx: r2((ring.cx + pose.offX) * scale),
    cy: r2((ring.cy + pose.offY) * scale),
    r: r2(ring.r * scale),
    strokeWidth: ring.strokeWidth,
    opacity: r2(ring.opacity),
    dash: ring.dash,
  }));

  const metaballs = pose.orbs
    .map((o) => ({ x: r2((offX + o.x) * scale), y: r2((offY + o.y) * scale), r: r2(o.r * scale) }))
    .filter((m) => m.r > 1.2);

  return {
    state: opts.state,
    bodyPath,
    eyes,
    dots,
    rings,
    metaballs,
    auraOpacity: r2(easeOutCubic(pose.auraOpacity)),
    offX: r2(offX * scale),
    offY: r2(offY * scale),
    scale,
  };
}

export function getPalette(state: BotState): Palette {
  return {
    fill: state === "error" ? "var(--tact-muted)" : "var(--tact)",
    eyeFill: "var(--tact-eye)",
    warn: "var(--tact-warn)",
    glowStart: "var(--tact-glow-1)",
    glowEnd: "var(--tact-glow-2)",
  };
}

export function renderRingsMarkup(frame: BotFrame, ringGradId: string): string {
  return frame.rings
    .map(
      (ring) =>
        `<circle cx="${ring.cx}" cy="${ring.cy}" r="${ring.r}" fill="none" stroke="url(#${ringGradId})" stroke-width="${ring.strokeWidth}" opacity="${ring.opacity}"${
          ring.dash ? ` stroke-dasharray="${ring.dash}"` : ""
        } />`,
    )
    .join("");
}

export function renderMetaballBodyMarkup(
  frame: BotFrame,
  pal: Palette,
  gooFilterId: string,
  glossGradId: string,
): string {
  const orbs = frame.metaballs
    .map((m) => `<circle cx="${m.x}" cy="${m.y}" r="${m.r}" style="fill:${pal.fill}" />`)
    .join("");
  return `<g filter="url(#${gooFilterId})"><path d="${frame.bodyPath}" style="fill:${pal.fill}" />${orbs}</g><path d="${frame.bodyPath}" fill="url(#${glossGradId})" opacity="0.7" />`;
}

/** 작은 단계의 몸: goo 필터·광택·메타볼 없이 path 하나(16px에서 blur는 뭉개지기만 하고 비용만 든다) */
export function renderBodyMarkup(frame: BotFrame, pal: Palette): string {
  return `<path d="${frame.bodyPath}" style="fill:${pal.fill}" />`;
}

export function renderEyesMarkup(frame: BotFrame, pal: Palette): string {
  return frame.eyes
    .filter((e) => e.alpha > 0.02)
    .map(
      (e) =>
        `<path d="${e.d}" transform="${e.matrix}" style="fill:${pal.eyeFill}" opacity="${r2(e.alpha)}" />`,
    )
    .join("");
}

export function renderDotsMarkup(frame: BotFrame, pal: Palette): string {
  return frame.dots
    .map(
      (d) =>
        `<circle cx="${d.x}" cy="${d.y}" r="${d.r}" style="fill:${
          d.accent ? pal.glowEnd : pal.warn
        }" opacity="${d.opacity}" />`,
    )
    .join("");
}
