import { blinkAt, eyeOutline, lerpEye, projectEyes, seedPhase, type EyeSpec, type HeadGaze } from "./eyes";
import { sampleGear } from "./gear";
import { applyLook } from "./follow";
import { TAU, clamp, lerp, loopNoise, noise, r2, smoothstep } from "./math";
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
  type SampleOptions,
} from "./types";

export interface StatePose {
  sil: Silhouette;
  offX: number;
  offY: number;
  gaze: HeadGaze;
  split: number;
  eyes: [EyeSpec, EyeSpec];
  allowBlink: boolean;
  lid: number;
}

export type Lod = "small" | "medium" | "large";
export const lodFor = (size: number): Lod => (size <= 20 ? "small" : size >= 96 ? "large" : "medium");
export const LOD_FPS: Record<Lod, number> = { small: 30, medium: 30, large: 60 };
export const SMALL_EYE_BOOST = 1.9;

export const BLEND_SEC = 0.42;

export interface Palette {
  fill: string;
  shade: string;
  eyeFill: string;
  gear: string;
  led: string;
  line: string;
}

export interface SvgLayerIds {
  ringGradId: string;
  glossGradId: string;
  gooFilterId: string;
}

const BASE_EYE: EyeSpec = { w: 0.165, h: 0.34, open: 1, arc: 0, slit: 0, squint: 0, tilt: 0 };

const MIN_EYE_PX = 1.2;

const BODY_WIDE = 1.1;

const BLINK_RATE: Partial<Record<BotState, number>> = { thinking: 0.7, writing: 1.3 };

const WANDER_CELL = 1.9;
const SACCADE = 0.16;

function wander(seed: number, t: number): { yaw: number; pitch: number } {
  const u = t - seedPhase(seed);
  const c = Math.floor(u / WANDER_CELL);
  const target = (k: number): [number, number] =>
    noise(seed + 2, k) < 0.4 ? [0, 0] : [(noise(seed + 3, k) * 2 - 1) * 7, (noise(seed + 4, k) * 2 - 1) * 3];
  const [a, b] = [target(c - 1), target(c)];
  const f = smoothstep(0, SACCADE, u - c * WANDER_CELL);
  return { yaw: lerp(a[0], b[0], f), pitch: lerp(a[1], b[1], f) };
}

const NOD_DELAY = 0.12;
const NOD_PRESS = 0.3;

export function nod(age: number): number {
  const d = age - NOD_DELAY;
  if (!(d >= 0 && d < 0.7)) return 0;
  if (d < NOD_PRESS) return -0.03 * Math.sin((Math.PI * d) / NOD_PRESS);
  const e = d - NOD_PRESS;
  return 0.01 * Math.exp(-10 * e) * Math.sin((Math.PI * e) / 0.15);
}

export function doneArc(age: number, reduced: boolean): number {
  if (reduced) return 0.85;
  return 0.85 * smoothstep(0.27, 0.45, age) * (1 - smoothstep(0.86, 1.06, age));
}

const POKE_SEC = 0.6;

export function poke(age: number | undefined): number {
  if (age === undefined || !(age >= 0 && age < POKE_SEC)) return 0;
  return 0.07 * Math.sin((Math.PI * age) / POKE_SEC) ** 2;
}

const FLINCH_DELAY = 0.36;

export function flinch(age: number): number {
  const x = (age - FLINCH_DELAY) / 0.07;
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
): Omit<StatePose, "lid"> {
  const mt = reducedMotion ? 0 : t;
  const w = reducedMotion ? 0 : wobble;
  const sway = w * (1 - clamp(quiet, 0, 1));
  const prof = baseProfile(shape);

  switch (state) {
    case "idle": {
      const breath = Math.sin(mt * 2.1);
      const look = wander(seed, mt);
      const radii = applyWave(prof, mt * 1.6, 0.01 * w, 3);
      return {
        sil: makeSilhouette(radii, { sx: 1 + 0.024 * breath * w, sy: 1 - 0.022 * breath * w }),
        offX: 0,
        offY: Math.sin(mt * 1.55) * 0.03 * sway,
        gaze: {
          yaw: (look.yaw + loopNoise(mt, [6.1, 9.7], seed + 5) * 2) * sway,
          pitch: -4 + (look.pitch + loopNoise(mt, [4.7, 7.3], seed + 6) * 1.5) * sway,
          roll: loopNoise(mt, [5.3, 8.9], seed + 8) * 1.5 * sway,
        },
        split: 16.5,
        eyes: [{ ...BASE_EYE }, { ...BASE_EYE }],
        allowBlink: true,
      };
    }

    case "retrieve": {
      const scan = Math.sin(mt * 2.4);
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
          roll: -5,
        },
        split: 16.0,
        eyes: [
          { ...BASE_EYE, h: 0.3, open: 0.85, squint: 0.22, tilt: -4 },
          { ...BASE_EYE, h: 0.3, open: 0.85, squint: 0.32 + Math.sin(mt * 1.7) * 0.06 * w, tilt: 4 },
        ],
        allowBlink: true,
      };
    }

    case "writing": {
      const beat = Math.sin(mt * 5.2);
      const sx = 1 - 0.045 * beat * w;
      const sy = 1 + 0.05 * beat * w;
      const radii = applyWave(prof, mt * 4.2, 0.028 * w, 4);
      return {
        sil: makeSilhouette(radii, { sx, sy, rot: Math.sin(mt * 2.6) * 0.05 * w }),
        offX: Math.sin(mt * 2.6) * 0.03 * w,
        offY: -Math.abs(beat) * 0.055 * w,
        gaze: {
          yaw: Math.sin(mt * 4.2) * 12 * w,
          pitch: -7 - Math.sin((mt * Math.PI) / 0.6) ** 2 * 5 * w,
          roll: Math.sin(mt * 2.6) * 4 * w,
        },
        split: 16.5,
        eyes: [
          { ...BASE_EYE, w: 0.175, h: 0.35, open: 1, slit: 0.4 },
          { ...BASE_EYE, w: 0.175, h: 0.35, open: 1, slit: 0.4 },
        ],
        allowBlink: true,
      };
    }

    case "done": {
      const breath = Math.sin((TAU * mt) / (3.9 * 1.25)) * w;
      const sq = nod(age);
      const sy = 1 + sq + 0.012 * breath;
      const sx = 1 - sq * 0.78 - 0.008 * breath;
      const bottom = prof[PROFILE_SAMPLES / 4]!;
      const arc = doneArc(age, reducedMotion);
      const k = arc / 0.85;
      const eye = { ...BASE_EYE, w: lerp(BASE_EYE.w, 0.19, k), h: lerp(BASE_EYE.h, 0.32, k), open: 1, arc };
      return {
        sil: makeSilhouette(applyWave(prof, mt * 1.6, 0.01 * w, 3), { sx, sy }),
        offX: 0,
        offY: (1 - sy) * bottom,
        gaze: { yaw: 0, pitch: 4, roll: 0 },
        split: 17.5,
        eyes: [{ ...eye }, { ...eye }],
        allowBlink: reducedMotion || age > 2.56,
      };
    }

    case "error": {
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
          { ...BASE_EYE, w: 0.2, h: 0.24, open: 0.45, tilt: 14 },
          { ...BASE_EYE, w: 0.2, h: 0.24, open: 0.45, tilt: -14 },
        ],
        allowBlink: true,
      };
    }
  }
}

function blendPose(a: StatePose, b: StatePose, t: number): StatePose {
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
    allowBlink: t < 0.5 ? a.allowBlink : b.allowBlink,
    lid: lerp(a.lid, b.lid, t),
  };
}

function buildPose(state: BotState, shape: BlobShape, t: number, wobble: number, reduced: boolean, seed: number, age = Infinity, quiet = 0): StatePose {
  const a = reduced ? Infinity : age;
  return { ...buildBase(state, shape, t, wobble, reduced, seed, a, quiet), lid: 1 };
}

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

type PoseOptions = SampleOptions & { from?: StatePose; prevStateAge?: number };

export function samplePose(opts: PoseOptions): StatePose {
  const style = { ...DEFAULT_STYLE, ...opts.style };
  const reduced = Boolean(opts.reducedMotion);
  const seed = opts.seed ?? 0;
  const target = buildPose(opts.state, style.shape, opts.time, style.wobble, reduced, seed, opts.stateAge, opts.quiet);
  const blend = opts.blend ?? 1;
  const source = opts.from ?? (opts.prevState && opts.prevState !== opts.state ? buildPose(opts.prevState, style.shape, opts.time, style.wobble, reduced, seed, opts.prevStateAge, opts.quiet) : undefined);
  if (!source || blend >= 1) return target;
  const pose = blendPose(source, target, smoothstep(0, 1, blend));
  if (!reduced && opts.state !== "done" && bigEyeChange(source, target)) pose.lid = Math.min(pose.lid, blinkIn(blend));
  return pose;
}

export interface Track {
  state: BotState;
  prev: BotState;
  at: number;
  prevAt: number;
  from?: StatePose;
}

export const startTrack = (state: BotState): Track => ({ state, prev: state, at: -Infinity, prevAt: -Infinity });

export const trackOptions = (tr: Track, time: number): Pick<PoseOptions, "state" | "prevState" | "blend" | "from" | "stateAge" | "prevStateAge"> => {
  const blend = clamp((time - tr.at) / BLEND_SEC, 0, 1);
  const stateAge = time - tr.at;
  return blend < 1 ? { state: tr.state, prevState: tr.prev, blend, from: tr.from, stateAge, prevStateAge: time - tr.prevAt } : { state: tr.state, stateAge };
};

export function retarget(tr: Track, next: BotState, time: number, base: Omit<SampleOptions, "state" | "time"> = {}): Track {
  if (next === tr.state) return tr;
  const o = trackOptions(tr, time);
  const from = o.blend === undefined ? undefined : samplePose({ ...base, ...o, time });
  return { state: next, prev: tr.state, at: time, prevAt: tr.at, from };
}


export function sampleBot(opts: PoseOptions): BotFrame {
  const style = { ...DEFAULT_STYLE, ...opts.style };
  const scale = opts.scale ?? 56;
  const reduced = Boolean(opts.reducedMotion);
  const pose = samplePose(opts);

  const looked = applyLook(opts.state, pose.gaze, reduced ? null : opts.look);
  const gaze: HeadGaze = looked.gaze;
  pose.offX += looked.leanX;
  pose.offY += looked.leanY - (reduced ? 0 : poke(opts.pokeAge));

  const offX = pose.sil.cx + pose.offX;
  const offY = pose.sil.cy + pose.offY;
  const shiftedSil: Silhouette = {
    ...pose.sil,
    sx: pose.sil.sx * BODY_WIDE,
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

  return {
    state: opts.state,
    bodyPath,
    bodyRot: r2(pose.sil.rot),
    eyes,
    offX: r2(offX * scale),
    offY: r2(offY * scale),
    scale,
    gear: sampleGear({ state: opts.state, prevState: opts.prevState, blend: opts.blend, time: opts.time, pts: bodyPts, gaze, reduced, quiet: opts.quiet, pokeAge: opts.boingAge ?? opts.pokeAge }),
  };
}

export function getPalette(state: BotState): Palette {
  const shade = state === "error" ? "var(--tact-shade-muted)" : "var(--tact-shade)";
  return {
    fill: state === "error" ? "var(--tact-muted)" : "var(--tact)",
    shade,
    eyeFill: "var(--tact-eye)",
    gear: "var(--tact-gear)",
    led: "var(--tact-led)",
    line: shade,
  };
}

export function renderPlushBodyMarkup(
  frame: BotFrame,
  pal: Palette,
  gooFilterId: string,
  glossGradId: string,
): string {
  const orbs = [...frame.gear.ears, ...frame.gear.tail]
    .map((m) => `<circle cx="${m.x}" cy="${m.y}" r="${m.r}" style="fill:${pal.fill}" />`)
    .join("");
  return `<g filter="url(#${gooFilterId})"><path d="${frame.bodyPath}" style="fill:${pal.fill}" />${orbs}</g><path d="${frame.bodyPath}" fill="url(#${glossGradId})" opacity="0.85" />`;
}

export function renderBodyMarkup(frame: BotFrame, pal: Palette, line = 0): string {
  const shapes = (style: string) => `<path d="${frame.bodyPath}" style="${style}" />${frame.gear.ears.map((e) => `<circle cx="${r2(e.x)}" cy="${r2(e.y)}" r="${r2(e.r)}" style="${style}" />`).join("")}`;
  return (line > 0 ? `<g stroke-width="${r2(line * 2)}" stroke-linejoin="round">${shapes(`fill:${pal.line};stroke:${pal.line}`)}</g>` : "") + shapes(`fill:${pal.fill}`);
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
