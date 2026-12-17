import type { HeadGaze } from "./eyes";
import type { Point } from "./shapes";
import { clamp, lerp, smoothstep } from "./math";
import type { BotState, MetaballOrb } from "./types";

type Feel = { ang: number; tilt: number; sway: number; hz: number; glow: number; pulse: number; tail: number; curl: number; wag: number; wagHz: number };

const FEEL: Record<BotState, Feel> = {
  idle: { ang: 0.04, tilt: 0, sway: 0.05, hz: 1.3, glow: 0, pulse: 0, tail: 0.25, curl: 1.4, wag: 0.12, wagHz: 1.6 },
  retrieve: { ang: 0, tilt: 0, sway: 0.04, hz: 8, glow: 1, pulse: 0.45, tail: 0.05, curl: 1.8, wag: 0.3, wagHz: 9 },
  thinking: { ang: 0.04, tilt: 0.35, sway: 0.06, hz: 0.9, glow: 0.8, pulse: 0.3, tail: 0.2, curl: 2.1, wag: 0.1, wagHz: 0.9 },
  writing: { ang: 0.04, tilt: 0, sway: 0.06, hz: 5, glow: 0.7, pulse: 0.15, tail: 0.2, curl: 1.5, wag: 0.16, wagHz: 5 },
  done: { ang: 0.02, tilt: 0, sway: 0.03, hz: 2, glow: 1, pulse: 0, tail: 0.05, curl: 1.8, wag: 0.4, wagHz: 11 },
  error: { ang: 1.15, tilt: 0, sway: 0, hz: 1, glow: 0, pulse: 0, tail: 1.1, curl: 0.15, wag: 0, wagHz: 1 },
};

export interface Gear {
  ears: MetaballOrb[];
  tail: MetaballOrb[];
  seam: string | null;
  band: string;
  bandW: number;
  cups: { x: number; y: number; rx: number; ry: number; deg: number }[];
  glow: number;
}

function earSeam(ears: MetaballOrb[], cx: number, y0: number, hh: number, gx: number, asym: number, hw: number): string | null {
  const [lb, lt, rb, rt] = ears as [MetaballOrb, MetaballOrb, MetaballOrb, MetaballOrb];
  const d = Math.hypot(rt.x - lt.x, rt.y - lt.y);
  const r = Math.min(lt.r, rt.r);
  if (d - lt.r - rt.r > 12) return null;
  const top = { x: (lt.x + rt.x) / 2, y: (lt.y + rt.y) / 2 - 0.35 * r };
  const bot = { x: ((lb.x + rb.x) / 2) * 0.5 + cx * 0.5, y: y0 + 0.06 * hh };
  const mid = { x: (top.x + bot.x) / 2 + (0.05 * gx + asym * 0.06) * hw, y: (top.y + bot.y) / 2 };
  return `M${n(top.x)} ${n(top.y)}Q${n(mid.x)} ${n(mid.y)} ${n(bot.x)} ${n(bot.y)}`;
}

export const renderSeamMarkup = (g: Gear, shade: string, width: number): string =>
  g.seam ? `<path d="${g.seam}" style="stroke:${shade}" stroke-opacity="0.55" stroke-width="${n(width)}" stroke-linecap="round" fill="none"/>` : "";

export const boing = (age: number | undefined): number => (age !== undefined && age >= 0 && age < 1.6 ? 0.4 * Math.exp(-age * 3.6) * Math.sin(age * 21) : 0);

export function sampleGear(o: { state: BotState; prevState?: BotState; blend?: number; time: number; pts: Point[]; gaze?: HeadGaze; reduced: boolean; quiet?: number; pokeAge?: number }): Gear {
  const b = o.prevState && o.prevState !== o.state ? smoothstep(0, 1, o.blend ?? 1) : 1;
  const a = FEEL[o.prevState ?? o.state];
  const z = FEEL[o.state];
  const f = (k: keyof Feel) => lerp(a[k], z[k], b);
  const t = o.reduced ? 0 : o.time;
  const calm = 1 - 0.8 * (o.quiet ?? 0);
  const xs = o.pts.map((p) => p.x);
  const ys = o.pts.map((p) => p.y);
  const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const cx = (x0 + x1) / 2;
  const cy = (y0 + y1) / 2;
  const hw = (x1 - x0) / 2;
  const hh = (y1 - y0) / 2;
  const gaze = o.gaze ?? { yaw: 0, pitch: 0, roll: 0 };
  const gx = Math.sin((gaze.yaw * Math.PI) / 180);
  const frontY = -Math.sin((gaze.pitch * Math.PI) / 180);
  const rollRad = ((gaze.roll * Math.PI) / 180) * 0.45;
  const angs: number[] = [];
  const ears = [-1, 1].flatMap((side, i) => {
    const wob = o.reduced ? 0 : f("sway") * calm * Math.sin(t * f("hz") + i * 1.7) + boing(o.pokeAge === undefined ? undefined : o.pokeAge - i * 0.07);
    const ang = f("ang") + (side > 0 ? f("tilt") : 0) + wob;
    angs.push(ang);
    const ax = cx + side * 0.38 * hw - 0.07 * gx * hw;
    const ay = cy - 0.6 * hh + 0.05 * frontY * hh + side * Math.sin(rollRad * 0.6) * 0.22 * hh;
    const at = (d: number, r: number) => ({ x: ax + side * d * hh * Math.sin(ang), y: ay - d * hh * Math.cos(ang), r: r * hw });
    return [at(0.3, 0.36), at(0.55, 0.42)];
  });
  const wag = o.reduced ? 0 : f("wag") * calm;
  const tail: MetaballOrb[] = [];
  let px = cx + (0.62 - 0.08 * gx) * hw;
  let py = cy + 0.58 * hh;
  const seg = 0.12 * hw;
  for (let k = 0; k < 6; k++) {
    const s = k / 5;
    const th = f("tail") - f("curl") * s * s + wag * Math.sin(t * f("wagHz") - s * 2) * s + boing(o.pokeAge === undefined ? undefined : o.pokeAge - 0.05 - s * 0.1) * s;
    if (k) {
      px += seg * Math.cos(th);
      py += seg * Math.sin(th);
    }
    tail.push({ x: px, y: py, r: (k === 5 ? 0.17 : 0.075) * hw, k: k === 5 ? 6 : 3 });
  }
  const rollDeg = (rollRad * 180) / Math.PI;
  const cups = [-1, 1].map((side) => ({
    x: cx + side * 0.96 * hw + 0.08 * gx * hw,
    y: cy + 0.05 * hh + 0.1 * frontY * hh + side * Math.sin(rollRad) * 0.32 * hw,
    rx: 0.23 * hw * (1 - side * 0.14 * gx),
    ry: 0.37 * hh,
    deg: rollDeg,
  }));
  const [lc, rc] = cups as [Gear["cups"][0], Gear["cups"][0]];
  const apexY = cy - 1.32 * hh + 0.1 * frontY * hh;
  const rollY = Math.sin(rollRad) * 0.25 * hw;
  const band = `M${n(lc.x - 0.02 * hw)} ${n(lc.y - 0.22 * hh)}C${n(cx - 1.05 * hw + 0.06 * gx * hw)} ${n(apexY - rollY)} ${n(cx + 1.05 * hw + 0.06 * gx * hw)} ${n(apexY + rollY)} ${n(rc.x + 0.02 * hw)} ${n(rc.y - 0.22 * hh)}`;
  const glow = clamp(f("glow") * (1 - f("pulse") + f("pulse") * (0.5 + 0.5 * Math.sin(t * 3.2))), 0, 1);
  return { ears, tail, seam: earSeam(ears, cx, y0, hh, gx, angs[1]! - angs[0]!, hw), band, bandW: 0.13 * hw, cups, glow };
}

const n = (v: number) => Math.round(v * 100) / 100;

export function renderHeadsetMarkup(g: Gear, gear: string, ledFill: string, minStroke: number, detail: boolean, id: string, shade = "var(--tact-shade)"): string {
  const w = Math.max(g.bandW, minStroke);
  const line = (extra: string, width: number, style: string) => `<path d="${g.band}"${extra} ${style} stroke-width="${n(width)}" stroke-linecap="round" fill="none"/>`;
  if (!detail)
    return (
      line("", w, `style="stroke:${gear}"`) +
      g.cups
        .map((c) => `<ellipse cx="${n(c.x)}" cy="${n(c.y)}" rx="${n(c.rx)}" ry="${n(c.ry)}" transform="rotate(${n(c.deg)} ${n(c.x)} ${n(c.y)})" style="fill:${gear}"/>`)
        .join("")
    );
  const defs =
    `<defs><radialGradient id="${id}-shell" cx="0.38" cy="0.26" r="0.85"><stop offset="0" stop-color="white" stop-opacity="0.24"/><stop offset="0.45" stop-color="white" stop-opacity="0.04"/><stop offset="1" stop-color="black" stop-opacity="0.32"/></radialGradient></defs>`;
  const band =
    line(` transform="translate(0 ${n(w * 0.68)})"`, w * 0.95, `style="stroke:${shade}" stroke-opacity="0.32"`) +
    line(` transform="translate(0 ${n(w * 0.34)})"`, w * 0.84, `style="stroke:${gear}"`) +
    line(` transform="translate(0 ${n(w * 0.34)})"`, w * 0.84, `stroke="black" stroke-opacity="0.26"`) +
    line("", w, `style="stroke:${gear}"`) +
    line(` transform="translate(0 ${n(-w * 0.22)})"`, w * 0.28, `stroke="white" stroke-opacity="0.22"`);
  const cups = g.cups
    .map((c, i) => {
      const side = i ? 1 : -1;
      const sx = c.x + side * c.rx * 0.16;
      const lx = sx + side * c.rx * 0.32;
      const ly = c.y + c.ry * 0.42;
      return (
        `<g transform="rotate(${n(c.deg)} ${n(c.x)} ${n(c.y)})">` +
        `<ellipse cx="${n(c.x - side * c.rx * 0.38)}" cy="${n(c.y)}" rx="${n(c.rx * 0.66)}" ry="${n(c.ry * 0.94)}" style="fill:${gear}"/>` +
        `<ellipse cx="${n(c.x - side * c.rx * 0.38)}" cy="${n(c.y)}" rx="${n(c.rx * 0.66)}" ry="${n(c.ry * 0.94)}" fill="black" opacity="0.24"/>` +
        `<ellipse cx="${n(sx)}" cy="${n(c.y)}" rx="${n(c.rx)}" ry="${n(c.ry)}" style="fill:${gear}"/>` +
        `<ellipse cx="${n(sx)}" cy="${n(c.y)}" rx="${n(c.rx)}" ry="${n(c.ry)}" fill="url(#${id}-shell)"/>` +
        `<ellipse cx="${n(sx)}" cy="${n(c.y)}" rx="${n(c.rx * 0.82)}" ry="${n(c.ry * 0.86)}" fill="none" stroke="white" stroke-opacity="0.18" stroke-width="${n(c.rx * 0.08)}"/>` +
        (g.glow > 0.02
          ? (g.glow > 0.25 ? `<circle cx="${n(lx)}" cy="${n(ly)}" r="${n(c.rx * 0.32)}" style="fill:${ledFill}" opacity="${n(0.24 * g.glow)}"/>` : "") +
            `<circle cx="${n(lx)}" cy="${n(ly)}" r="${n(c.rx * 0.16)}" style="fill:${ledFill}" opacity="${n(0.4 + 0.6 * g.glow)}"/>`
          : "") +
        `</g>`
      );
    })
    .join("");
  return defs + band + cups;
}

export function renderCheeksMarkup(eyes: { x: number; y: number; alpha: number; side?: -1 | 1 }[], scale: number): string {
  return eyes
    .map((e, i) => {
      if (e.alpha <= 0.02) return "";
      const out = e.side ?? (i === 0 ? -1 : 1);
      return `<ellipse cx="${n(e.x + out * 0.19 * scale)}" cy="${n(e.y + 0.34 * scale)}" rx="${n(0.115 * scale)}" ry="${n(0.062 * scale)}" style="fill:var(--tact-cheek)" opacity="${n(0.2 * e.alpha)}"/>`;
    })
    .join("");
}

export const eyeCenters = (eyes: { matrix: string; alpha: number }[]) =>
  eyes.map((e) => {
    const m = (e.matrix.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
    return { x: m[4] ?? 0, y: m[5] ?? 0, alpha: e.alpha };
  });

export function renderEye(d: string, transform: string, opacity: number, eyeFill: string, lidPaths: string, id: string): string {
  const eye = `<path d="${d}" style="fill:${eyeFill}"/>`;
  if (!lidPaths) return `<g transform="${transform}" opacity="${n(opacity)}">${eye}</g>`;
  return (
    `<defs><mask id="${id}-m" maskUnits="userSpaceOnUse" x="-300" y="-300" width="600" height="600"><path d="${d}" fill="white"/><g fill="black">${lidPaths}</g></mask></defs>` +
    `<g transform="${transform}" opacity="${n(opacity)}"><g mask="url(#${id}-m)">${eye}</g></g>`
  );
}
