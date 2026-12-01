// 비교용 v1 고정본 (tact-lab.html): app/src/tact/engine.ts를 83662af에서 그대로 얼렸다. 고치지 않는다
// bot-lab에서 옮김 (docs/design/tact.md)
import { blinkOpen, eyePath, lerpEye, projectEyes, type EyeSpec, type HeadGaze } from "./eyes";
import { TAU, clamp, easeInOutSine, easeOutBack, easeOutCubic, lerp, r2 } from "./math";
import {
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

interface StatePose {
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
}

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

const BASE_EYE: EyeSpec = { w: 0.165, h: 0.34, open: 1, happy: 0, tilt: 0 };

function buildPose(
  state: BotState,
  shape: BlobShape,
  t: number,
  wobble: number,
  reducedMotion: boolean,
): StatePose {
  const mt = reducedMotion ? 0 : t;
  const w = reducedMotion ? 0 : wobble;
  const prof = baseProfile(shape);

  switch (state) {
    case "idle": {
      const breath = Math.sin(mt * 2.1);
      const floatY = Math.sin(mt * 1.55) * 0.03 * w;
      const sx = 1 + 0.024 * breath * w;
      const sy = 1 - 0.022 * breath * w;
      const radii = applyWave(prof, mt * 1.6, 0.01 * w, 3);
      return {
        sil: makeSilhouette(radii, { sx, sy }),
        offX: 0,
        offY: floatY,
        gaze: {
          yaw: Math.sin(mt * 0.65) * 9 * w,
          pitch: -4 + Math.sin(mt * 0.9 + 1.1) * 4 * w,
          roll: Math.sin(mt * 0.55) * 2.5 * w,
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
          { ...BASE_EYE, h: 0.36, open: 0.95 },
          { ...BASE_EYE, h: 0.36, open: 0.95 },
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
          roll: -6 * w,
        },
        split: 16.0,
        eyes: [
          { ...BASE_EYE, h: 0.28, open: 0.85, tilt: -4 },
          { ...BASE_EYE, h: 0.28, open: 0.85, tilt: 4 },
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
          pitch: -7 + Math.sin(mt * 5.2) * 4 * w,
          roll: Math.sin(mt * 2.6) * 4 * w,
        },
        split: 16.5,
        eyes: [
          { ...BASE_EYE, w: 0.175, h: 0.35, open: 1 },
          { ...BASE_EYE, w: 0.175, h: 0.35, open: 1 },
        ],
        dots,
        rings: [{ cx: 0, cy: 0, r: 1.18, strokeWidth: 2, opacity: 0.42 }],
        auraOpacity: 1,
        allowBlink: true,
      };
    }

    case "done": {
      const cycle = (mt * 0.75) % 1;
      const jump = reducedMotion ? 0 : Math.sin(Math.min(cycle * 2.2, 1) * Math.PI) * 0.14;
      const squash = reducedMotion ? 0 : Math.sin(cycle * TAU) * 0.045;
      const radii = applyWave(prof, mt * 2.4, 0.012 * w, 3);
      return {
        sil: makeSilhouette(radii, {
          sx: 1 - squash * 0.7 * w,
          sy: 1 + squash * w,
        }),
        offX: 0,
        offY: -jump * w,
        gaze: { yaw: 0, pitch: 8, roll: 0 },
        split: 17.5,
        eyes: [
          { ...BASE_EYE, w: 0.19, h: 0.32, open: 1, happy: 1 },
          { ...BASE_EYE, w: 0.19, h: 0.32, open: 1, happy: 1 },
        ],
        dots: [
          { x: -0.98, y: -0.95, r: 0.065, opacity: 0.85, accent: true },
          { x: 1.02, y: -0.82, r: 0.055, opacity: 0.75, accent: true },
        ],
        rings: [
          {
            cx: 0,
            cy: -jump * w,
            r: 1.2 + cycle * 0.15,
            strokeWidth: 2.2,
            opacity: 0.5 * (1 - cycle * 0.6),
          },
        ],
        auraOpacity: 0.85,
        allowBlink: false,
      };
    }

    case "error": {
      const shake = reducedMotion ? 0 : Math.sin(mt * 10) * Math.exp(-((mt % 2.4) * 2.2)) * 0.06;
      const radii = applyWave(prof, mt * 1.4, 0.01 * w, 2);
      return {
        sil: makeSilhouette(radii, {
          sx: 1.04,
          sy: 0.93,
          rot: -0.07,
        }),
        offX: shake * w,
        offY: 0.05,
        gaze: { yaw: -6, pitch: -8, roll: -12 },
        split: 16.0,
        eyes: [
          { ...BASE_EYE, w: 0.18, h: 0.24, open: 0.55, tilt: 14 },
          { ...BASE_EYE, w: 0.18, h: 0.24, open: 0.55, tilt: -14 },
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
  };
}

function buildMetaballs(
  sil: Silhouette,
  state: BotState,
  t: number,
  scale: number,
  wobble: number,
  reduced: boolean,
): MetaballOrb[] {
  const mt = reduced ? 0 : t;
  const w = reduced ? 0 : wobble;
  const cx = sil.cx * scale;
  const cy = sil.cy * scale;

  const orbs: { dx: number; dy: number; r: number }[] = [];
  if (state === "idle") {
    for (let i = 0; i < 2; i++) {
      const a = mt * 1.1 + i * Math.PI;
      const dist = (0.76 + 0.18 * Math.sin(mt * 1.8 + i * 2)) * w;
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
    const cycle = (mt * 0.75) % 1;
    const burst = Math.sin(cycle * Math.PI) * 0.32 * w;
    for (let i = 0; i < 3; i++) {
      const a = -Math.PI / 2 + (i - 1) * 0.9;
      orbs.push({ dx: Math.cos(a) * (0.72 + burst), dy: Math.sin(a) * (0.72 + burst), r: 0.2 });
    }
  } else {
    orbs.push({ dx: -0.58, dy: 0.68 + Math.sin(mt * 2) * 0.06 * w, r: 0.23 });
    orbs.push({ dx: 0.58, dy: 0.72 - Math.sin(mt * 2) * 0.06 * w, r: 0.21 });
  }

  return orbs.map((o) => ({
    x: r2(cx + o.dx * scale),
    y: r2(cy + o.dy * scale),
    r: r2(o.r * scale),
  }));
}

/** Samples a deterministic metaball slime frame for a given state and timestamp. */
export function sampleBot(opts: SampleOptions): BotFrame {
  const style = { ...DEFAULT_STYLE, ...opts.style };
  const scale = opts.scale ?? 56;
  const reduced = Boolean(opts.reducedMotion);
  const target = buildPose(opts.state, style.shape, opts.time, style.wobble, reduced);

  let pose = target;
  const isBlending = opts.prevState && opts.prevState !== opts.state && opts.blend !== undefined && opts.blend < 1;
  const k = isBlending
    ? clamp(opts.state === "done" ? easeOutBack(opts.blend!) : easeInOutSine(opts.blend!), 0, 1.08)
    : 1;

  if (isBlending && opts.prevState) {
    const prev = buildPose(opts.prevState, style.shape, opts.time, style.wobble, reduced);
    pose = blendPose(prev, target, k);
  }

  const gaze: HeadGaze = { ...pose.gaze };
  if (opts.look) {
    gaze.yaw = lerp(gaze.yaw, opts.look.x * 26, 0.72);
    gaze.pitch = lerp(gaze.pitch, -opts.look.y * 20, 0.72);
    gaze.roll = lerp(gaze.roll, opts.look.x * 6, 0.45);
  }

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
  const lid = !reduced && pose.allowBlink ? blinkOpen(opts.time) : 1;

  const eyes = eyeCenters.map((ep, i) => {
    const spec = pose.eyes[i]!;
    const depthAlpha = clamp((ep.depth - 0.15) * 2.5, 0, 1);
    const w = spec.w * scale * style.eyeScale;
    const h = spec.h * scale * style.eyeScale;
    const d = eyePath(w, h, spec.open * lid, spec.happy);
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

  const nextOrbs = buildMetaballs(shiftedSil, opts.state, opts.time, scale, style.wobble, reduced);
  const orbT = isBlending ? easeInOutSine(opts.blend!) : 1;
  const metaballs =
    isBlending && opts.prevState
      ? [
          ...buildMetaballs(shiftedSil, opts.prevState, opts.time, scale, style.wobble, reduced).map((m) => ({
            ...m,
            r: r2(m.r * (1 - orbT)),
          })),
          ...nextOrbs.map((m) => ({ ...m, r: r2(m.r * orbT) })),
        ].filter((m) => m.r > 1.2)
      : nextOrbs;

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
