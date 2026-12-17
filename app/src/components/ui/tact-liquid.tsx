import { useEffect, useId, useMemo, useRef, useState } from "react";
import { FOLLOW_REST, followLook, pointerLook, stepFollow } from "@/tact/follow";
import { SMALL_EYE_BOOST, getPalette, lodFor, retarget, sampleBot, startTrack, trackOptions } from "@/tact/engine";
import type { BotFrame, BotState } from "@/tact/types";
import { type Liquid, type Scene, createLiquid } from "@/tact/liquid";
import { renderCheeksMarkup, renderEye, renderHeadsetMarkup, renderSeamMarkup } from "@/tact/gear";
import { type Reaction, REACT_SEC, giggleShake, pickReaction, reactionLids } from "@/tact/react";
import { cn } from "./utils";

const SCALE = 70;
const TAU = Math.PI * 2;
const r2 = (n: number) => Math.round(n * 100) / 100;

class Sod {
  k1 = 0;
  k2 = 0;
  k3 = 0;
  xp: number;
  y: number;
  yd = 0;
  constructor(f: number, z: number, r: number, x0: number) {
    this.set(f, z, r);
    this.xp = x0;
    this.y = x0;
  }
  set(f: number, z: number, r: number) {
    this.k1 = z / (Math.PI * f);
    this.k2 = 1 / (2 * Math.PI * f) ** 2;
    this.k3 = (r * z) / (2 * Math.PI * f);
  }
  step(dt: number, x: number) {
    const xd = (x - this.xp) / dt;
    this.xp = x;
    const k2 = Math.max(this.k2, (dt * dt) / 2 + (dt * this.k1) / 2, dt * this.k1);
    this.y += dt * this.yd;
    this.yd += (dt * (x + this.k3 * xd - this.y - this.k1 * this.yd)) / k2;
    return this.y;
  }
}

const POSE: Record<BotState, { sy: number; f: number; z: number; r: number }> = {
  idle: { sy: 1, f: 2, z: 0.7, r: 0 },
  retrieve: { sy: 0.97, f: 3, z: 0.8, r: 0 },
  thinking: { sy: 1.05, f: 1.6, z: 0.9, r: 0 },
  writing: { sy: 0.96, f: 3, z: 0.7, r: 0 },
  done: { sy: 1, f: 3, z: 1, r: 0 },
  error: { sy: 0.9, f: 2.2, z: 0.55, r: -1.2 },
};

type Lid = import("@/tact/react").Lid;
const L = (up = 0, ang = 0, bend = 0, low = 0, lowBend = 0): Lid => ({ up, ang, bend, low, lowBend });
const LIDS: Record<BotState, [Lid, Lid]> = {
  idle: [L(), L()],
  retrieve: [L(0.24, 9), L(0.24, 9)],
  thinking: [L(0.36, -6, 0.1), L(0.12, 4)],
  writing: [L(0.34, 0, 0.25), L(0.34, 0, 0.25)],
  done: [L(), L()],
  error: [L(0.3, -13), L(0.3, -13)],
};
const LID_KEYS = ["up", "ang", "bend", "low", "lowBend"] as const;

type Spring = { x: number; v: number };
function spring(s: Spring, target: number, dt: number, k: number, z: number) {
  const c = 2 * z * Math.sqrt(k);
  const n = Math.ceil(dt / 0.008);
  for (let i = 0; i < n; i++) {
    s.v += (k * (target - s.x) - c * s.v) * (dt / n);
    s.x += s.v * (dt / n);
  }
}

const nums = (t: string) => (t.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
const translateOf = (m: string) => {
  const n = nums(m);
  return [n[4] ?? 0, n[5] ?? 0] as const;
};
function bbox(d: string) {
  const n = nums(d);
  const xs = n.filter((_, i) => i % 2 === 0);
  const ys = n.filter((_, i) => i % 2 === 1);
  return [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)] as const;
}

function lids(d: string, lid: Lid, side: number) {
  const [x0, x1, y0, y1] = bbox(d);
  const w = x1 - x0;
  const h = y1 - y0;
  const mx = (x0 + x1) / 2;
  let out = "";
  if (lid.up > 0.01) {
    const e = y0 + lid.up * h;
    out += `<path d="M${r2(x0 - w)} ${r2(y0 - h)}L${r2(x1 + w)} ${r2(y0 - h)}L${r2(x1 + w)} ${r2(e)}Q${r2(mx)} ${r2(e + lid.bend * h)} ${r2(x0 - w)} ${r2(e)}Z" transform="rotate(${r2(lid.ang * side)} ${r2(mx)} ${r2(e)})"/>`;
  }
  if (lid.low > 0.01) {
    const e = y1 - lid.low * h;
    out += `<path d="M${r2(x0 - w)} ${r2(y1 + h)}L${r2(x1 + w)} ${r2(y1 + h)}L${r2(x1 + w)} ${r2(e)}Q${r2(mx)} ${r2(e - lid.lowBend * h)} ${r2(x0 - w)} ${r2(e)}Z"/>`;
  }
  return out;
}

type Anim = {
  track: ReturnType<typeof startTrack>;
  clock: number;
  last: number;
  state: BotState;
  eye: Spring;
  rippleAt: number;
  rippleAmp: number;
  surpriseUntil: number;
  scene: Scene | null;
  pending: { state: BotState; at: number } | null;
  body: Sod;
  eyes: Sod[][];
  lid: [Lid, Lid];
  blinkAt: number;
  saccades: number;
  g0: number | null;
  fol: typeof FOLLOW_REST;
  ptr: { x: number; y: number } | null;
  pokeAt: number;
  pressed: boolean;
  react: Reaction | null;
  reactAt: number;
  taps: number[];
};

function markup(f: BotFrame, a: Anim, ids: { goo: string; uid: string }, small: boolean, cssSize: number, gl = false) {
  const pal = getPalette(f.state);
  const R = SCALE;
  const cx = f.offX;
  const cy = f.offY;
  const age = a.clock - a.rippleAt;
  const rip = age >= 0 && age < 2 ? a.rippleAmp * Math.exp(-age / 0.35) * Math.sin(TAU * 3.2 * age) : 0;
  const ps = a.body.y;
  const sx = (1 + rip) / Math.sqrt(ps);
  const sy = (1 - rip) * ps;
  const footY = cy + R * 0.95;
  const jx = giggleShake(a.react, a.clock - a.reactAt) * R;
  const outer = `translate(${r2(cx + jx)} ${r2(footY)}) scale(${r2(sx * 1000) / 1000} ${r2(sy * 1000) / 1000}) translate(${r2(-cx)} ${r2(-footY)})`;

  const eyeK = a.eye.x;

  const blink = (() => {
    const u = (a.clock - a.blinkAt) / 0.16;
    return u < 0 || u > 1 ? 0 : 1 - Math.abs(2 * u - 1);
  })();
  const gyNow = f.eyes.length ? (f.eyes.reduce((s, e) => s + translateOf(e.matrix)[1], 0) / f.eyes.length - cy) / R : 0;
  const vert = a.g0 === null ? 1 : gyNow < a.g0 ? 1 + 0.05 * Math.min(1, (a.g0 - gyNow) / 0.12) : 1 - 0.1 * Math.min(1, (gyNow - a.g0) / 0.12);
  const eyes = f.eyes
    .map((e, i) => {
      if (e.alpha <= 0.02) return "";
      const n = nums(e.matrix);
      const fol = a.eyes[i];
      const ex = fol ? fol[0]!.y : (n[4] ?? 0);
      const ey = fol ? fol[1]!.y : (n[5] ?? 0);
      const speed = fol ? Math.hypot(fol[0]!.yd, fol[1]!.yd) : 0;
      const q = Math.min(1, speed / 160);
      const ky = eyeK * vert * (1 - 0.25 * q);
      const kx = eyeK * vert * (1 + 0.1 * q);
      const side = i === 0 ? 1 : -1;
      const lid = eyeK > 1.14 ? L() : a.lid[i]!;
      const shut = { ...lid, up: Math.max(lid.up, blink * 1.05) };
      const cheek = f.state === "error" ? "" : renderCheeksMarkup([{ x: ex, y: ey, alpha: e.alpha, side: i === 0 ? -1 : 1 }], R);
      const tf = `matrix(${n.slice(0, 4).join(" ")} ${r2(ex)} ${r2(ey)}) scale(${r2(kx * 1000) / 1000} ${r2(ky * 1000) / 1000})`;
      return cheek + renderEye(e.d, tf, e.alpha, pal.eyeFill, lids(e.d, shut, side), `${ids.uid}-e${i}`);
    })
    .join("");
  const headset = renderHeadsetMarkup(f.gear, pal.gear, pal.led, 250 / cssSize, !small, `${ids.uid}-h`, pal.shade);
  const eyesG = `<g>${small ? "" : renderSeamMarkup(f.gear, pal.shade, gl ? 145 / cssSize : 1.2)}${headset}${eyes}</g>`;

  if (small) return `<g transform="${outer}"><path d="${f.bodyPath}" style="fill:${pal.fill}"/>${f.gear.ears.map((e) => `<circle cx="${r2(e.x)}" cy="${r2(e.y)}" r="${r2(e.r)}" style="fill:${pal.fill}"/>`).join("")}${eyesG}</g>`;

  const orbs = [...f.gear.ears, ...f.gear.tail];

  if (gl) {
    const [x0, x1, y0, y1] = bbox(f.bodyPath);
    const tx = (x: number) => cx + jx + (x - cx) * sx;
    const ty = (y: number) => footY + (y - footY) * sy;
    a.scene = {
      body: [tx((x0 + x1) / 2), ty((y0 + y1) / 2), ((x1 - x0) / 2) * sx, ((y1 - y0) / 2) * sy],
      rot: f.bodyRot,
      orbs: orbs.map((o) => [tx(o.x), ty(o.y), o.r * Math.sqrt(sx * sy), o.k ?? 0] as [number, number, number, number]),
      cssSize,
    };
    return `<g transform="${outer}">${eyesG}</g>`;
  }
  const id = (s: string) => `${ids.uid}-${s}`;
  const litVar = f.state === "error" ? "var(--tact-lit-muted)" : "var(--tact-lit)";
  const defs =
    `<radialGradient id="${id("depth")}" gradientUnits="userSpaceOnUse" cx="${r2(cx + R * 0.14)}" cy="${r2(cy - R * 0.24)}" r="${r2(R * 1.25)}">` +
    `<stop offset="0" stop-color="#fff" stop-opacity="0.26"/><stop offset="0.52" stop-color="#fff" stop-opacity="0"/><stop offset="0.86" style="stop-color:${pal.shade}" stop-opacity="0.26"/><stop offset="1" style="stop-color:${litVar}" stop-opacity="0.45"/></radialGradient>` +
    `<linearGradient id="${id("rim")}" gradientUnits="userSpaceOnUse" x1="${r2(cx + R * 0.5)}" y1="${r2(cy - R)}" x2="${r2(cx - R * 0.3)}" y2="${r2(cy + R * 0.6)}"><stop offset="0" stop-color="#fff" stop-opacity="0.55"/><stop offset="1" style="stop-color:${litVar}" stop-opacity="0.35"/></linearGradient>` +
    `<clipPath id="${id("clip")}"><path d="${f.bodyPath}"/>${orbs.map((o) => `<circle cx="${r2(o.x)}" cy="${r2(o.y)}" r="${r2(o.r)}"/>`).join("")}</clipPath>`;

  const fillTwice = (shape: string) => `${shape.replace("/>", ` style="fill:${pal.fill}"/>`)}${shape.replace("/>", ` fill="url(#${id("depth")})"/>`)}`;
  const body =
    `<g filter="url(#${ids.goo})">${fillTwice(`<path d="${f.bodyPath}"/>`)}` +
    orbs.map((o) => fillTwice(`<circle cx="${r2(o.x)}" cy="${r2(o.y)}" r="${r2(o.r)}"/>`)).join("") +
    `</g>`;
  const lit =
    `<g clip-path="url(#${id("clip")})">` +
    `<path d="${f.bodyPath}" fill="none" stroke="url(#${id("rim")})" stroke-width="${r2(R * 0.11)}" opacity="0.5"/>` +
    `</g>`;
  return `<defs>${defs}</defs><g transform="${outer}">${body}${lit}${eyesG}</g>`;
}

const SLOW_GAP_MS = 25;
const PROBE_FRAMES = 90;
const median = (xs: number[]) => [...xs].sort((x, y) => x - y)[xs.length >> 1]!;

export function TactLiquid({ state, size, animate = true, follow = false, surprise = 0, gl = true, label, className }: { state: BotState; size: number; animate?: boolean; follow?: boolean; surprise?: number; gl?: boolean; label?: string; className?: string }) {
  const uid = useId().replace(/:/g, "");
  const ids = useMemo(() => ({ goo: `tl-goo-${uid}`, uid: `tl-${uid}` }), [uid]);
  const seed = useMemo(() => [...uid].reduce((h, c) => (Math.imul(h, 31) + c.charCodeAt(0)) | 0, 0), [uid]);
  const small = lodFor(size) === "small";
  const g = useRef<SVGGElement>(null);
  const a = useRef<Anim>({
    track: startTrack(state),
    clock: 0,
    last: 0,
    state,
    eye: { x: 1, v: 0 },
    rippleAt: -10,
    rippleAmp: 0,
    surpriseUntil: -10,
    scene: null,
    pending: null,
    body: new Sod(POSE[state].f, POSE[state].z, POSE[state].r, POSE[state].sy),
    eyes: [],
    lid: [{ ...LIDS[state][0] }, { ...LIDS[state][1] }],
    blinkAt: -10,
    saccades: 0,
    g0: null,
    fol: FOLLOW_REST,
    ptr: null,
    pokeAt: -10,
    pressed: false,
    react: null,
    reactAt: -10,
    taps: [],
  });
  const svg = useRef<SVGSVGElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const liquid = useRef<Liquid | null>(null);
  const [glOn, setGlOn] = useState(gl);
  const probe = useRef<{ phase: "gl" | "svg" | "done"; gl: number }>({ phase: "gl", gl: 0 });
  useEffect(() => setGlOn(gl), [gl]);
  useEffect(() => {
    if (!glOn || !canvas.current) return;
    const l = createLiquid(canvas.current, size * 1.5, () => setGlOn(false));
    if (!l) return setGlOn(false);
    liquid.current = l;
    return () => {
      l.dispose();
      liquid.current = null;
    };
  }, [glOn, size]);

  useEffect(() => {
    const s = a.current;
    if ((s.pending?.state ?? s.state) === state) return;
    const wait = state === "retrieve" || state === "thinking" ? 0.16 : 0;
    s.pending = { state, at: s.clock + wait };
  }, [state]);

  useEffect(() => {
    if (!surprise) return;
    const s = a.current;
    s.surpriseUntil = s.clock + 1.4;
    s.rippleAt = s.clock;
    s.rippleAmp = 0.1;
  }, [surprise]);

  useEffect(() => {
    const s = a.current;
    const frame = (dt: number, reduced: boolean) => {
      if (s.pending && (reduced || s.clock >= s.pending.at)) {
        const next = s.pending.state;
        s.pending = null;
        s.track = retarget(s.track, next, s.clock, { seed });
        s.state = next;
        const p = POSE[next];
        s.body.set(p.f, p.z, p.r);
      }
      if (dt > 0) {
        s.clock += dt;
        const age = s.clock - s.reactAt;
        s.body.step(dt, s.pressed ? 0.84 : s.pending ? 0.95 : s.react === "pout" && age < REACT_SEC.pout ? 0.93 : POSE[s.state].sy);
        const k = 1 - Math.exp(-dt * (s.react === "wink" ? 22 : 10));
        (reactionLids(s.react, age) ?? LIDS[s.state]).forEach((want, i) => LID_KEYS.forEach((key) => (s.lid[i]![key] += (want[key] - s.lid[i]![key]) * k)));
        spring(s.eye, s.clock < s.surpriseUntil ? 1.28 : 1, dt, 260, 0.38);
        const el = svg.current;
        if (follow && lodFor(size) === "large" && el) s.fol = stepFollow(s.fol, pointerLook(s.ptr, el.getBoundingClientRect()), dt);
      } else if (reduced) {
        s.body = new Sod(1, 1, 0, POSE[s.state].sy);
        LIDS[s.state].forEach((want, i) => (s.lid[i] = { ...want }));
        s.fol = FOLLOW_REST;
      }
      const cssSize = svg.current?.clientWidth || size;
      const f = sampleBot({ ...trackOptions(s.track, s.clock), time: s.clock, seed, look: followLook(s.fol), pokeAge: s.clock - s.pokeAt, boingAge: s.clock - s.reactAt, reducedMotion: reduced, scale: SCALE, size: cssSize, ...(small ? { style: { eyeScale: SMALL_EYE_BOOST } } : {}) });
      if (s.g0 === null && f.eyes.length) s.g0 = (f.eyes.reduce((t, e) => t + translateOf(e.matrix)[1], 0) / f.eyes.length - f.offY) / SCALE;
      if (s.eyes.length !== f.eyes.length) s.eyes = f.eyes.map((e, i) => translateOf(e.matrix).map((v) => new Sod(i ? 6 : 9, 0.8, 0, v)));
      if (dt > 0) {
        let fast = 0;
        f.eyes.forEach((e, i) => {
          const [x, y] = translateOf(e.matrix);
          s.eyes[i]![0]!.step(dt, x);
          s.eyes[i]![1]!.step(dt, y);
          fast = Math.max(fast, Math.hypot(s.eyes[i]![0]!.yd, s.eyes[i]![1]!.yd));
        });
        if (fast > 220 && s.clock - s.blinkAt > 1) {
          s.saccades += 1;
          if ((s.saccades * 0.618) % 1 < 0.4) s.blinkAt = s.clock;
          else s.blinkAt = s.clock - 0.9;
        }
      } else {
        s.eyes = f.eyes.map((e, i) => translateOf(e.matrix).map((v) => new Sod(i ? 6 : 9, 0.8, 0, v)));
      }
      if (g.current) g.current.innerHTML = markup(f, s, ids, small, cssSize, Boolean(liquid.current));
      if (liquid.current && s.scene) liquid.current.draw(s.scene, f.state === "error");
    };

    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
    let raf = 0;
    let seen = true;
    const gaps: number[] = [];
    const pr = probe.current;
    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      const gap = s.last ? now - s.last : 16;
      s.last = now;
      const measuring = (pr.phase === "gl" && liquid.current) || (pr.phase === "svg" && !liquid.current);
      if (measuring && gaps.length < PROBE_FRAMES) {
        gaps.push(gap);
        if (gaps.length === PROBE_FRAMES) {
          const m = median(gaps);
          if (pr.phase === "gl" && m > SLOW_GAP_MS) {
            pr.phase = "svg";
            pr.gl = m;
            setGlOn(false);
          } else {
            if (pr.phase === "svg" && m >= pr.gl * 0.8) setGlOn(true);
            pr.phase = "done";
          }
        }
      }
      frame(Math.min(gap / 1000, 0.064), false);
    };
    const run = () => {
      cancelAnimationFrame(raf);
      s.last = 0;
      gaps.length = 0;
      if (animate && seen && !document.hidden && !reduce.matches) raf = requestAnimationFrame(tick);
      else frame(0, reduce.matches);
    };
    const io = new IntersectionObserver(([e]) => {
      seen = Boolean(e?.isIntersecting);
      run();
    });
    if (svg.current) io.observe(svg.current);
    reduce.addEventListener("change", run);
    document.addEventListener("visibilitychange", run);
    const move = (e: PointerEvent) => void (s.ptr = { x: e.clientX, y: e.clientY });
    const away = (e: PointerEvent) => void (e.relatedTarget === null && (s.ptr = null));
    if (follow) {
      window.addEventListener("pointermove", move, { passive: true });
      document.addEventListener("pointerout", away);
    }
    run();
    return () => {
      cancelAnimationFrame(raf);
      io.disconnect();
      reduce.removeEventListener("change", run);
      document.removeEventListener("visibilitychange", run);
      window.removeEventListener("pointermove", move);
      document.removeEventListener("pointerout", away);
    };
  }, [animate, follow, ids, seed, size, small, glOn]);

  const press = () => {
    const s = a.current;
    s.pressed = true;
    const up = () => {
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      s.pressed = false;
      const { kind, taps } = pickReaction(s.taps, s.clock, s.react, Math.random());
      s.taps = taps;
      s.react = kind;
      s.reactAt = s.clock;
      if (kind === "hop") s.pokeAt = s.clock;
      if (kind === "surprise") {
        s.surpriseUntil = s.clock + REACT_SEC.surprise;
        s.rippleAt = s.clock;
        s.rippleAmp = 0.1;
      }
    };
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  };

  return (
    <div className={cn("relative shrink-0", className)} style={className ? undefined : { width: size, height: size }} onPointerDown={follow ? press : undefined}>
      {glOn && <canvas ref={canvas} aria-hidden className="pointer-events-none absolute -top-1/4 -left-1/4 size-[150%]" />}
      <svg ref={svg} viewBox="-104 -116 208 208" fill="none" className="relative size-full overflow-visible" {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })}>
        <defs>
          <filter id={ids.goo} x="-60%" y="-60%" width="220%" height="220%" colorInterpolationFilters="sRGB">
            <feGaussianBlur in="SourceGraphic" stdDeviation="5.5" result="blur" />
            <feColorMatrix in="blur" mode="matrix" values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 22 -9" result="goo" />
            <feComposite in="SourceGraphic" in2="goo" operator="atop" result="body" />
            <feTurbulence type="fractalNoise" baseFrequency="0.75" numOctaves="2" seed="7" result="fur" />
            <feDisplacementMap in="body" in2="fur" scale="2.2" xChannelSelector="R" yChannelSelector="G" />
          </filter>
        </defs>
        <g ref={g} />
      </svg>
    </div>
  );
}
