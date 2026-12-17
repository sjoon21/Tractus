import { useEffect, useId, useLayoutEffect, useMemo, useRef } from "react";
import { LOD_FPS, SMALL_EYE_BOOST, getPalette, lodFor, renderBodyMarkup, renderEyesMarkup, renderPlushBodyMarkup, retarget, sampleBot, startTrack, trackOptions } from "@/tact/engine";
import { eyeCenters, renderCheeksMarkup, renderHeadsetMarkup, renderSeamMarkup } from "@/tact/gear";
import { seedPhase } from "@/tact/eyes";
import { FOLLOW_REST, QUIET_FPS, followLook, pointerLook, stepFollow, stepQuiet } from "@/tact/follow";
import { FILLER_AFTER_MS, fillerFor } from "@/tact/lines";
import type { BotFrame, BotState, SampleOptions } from "@/tact/types";
import { useElapsed } from "@/tact/useElapsed";
import { cn } from "./utils";

const MAX_DT = 0.064;

type Ids = { gloss: string; goo: string; h: string };

function layers(frame: BotFrame, ids: Ids, size: number): [string, string] {
  const pal = getPalette(frame.state);
  const headset = renderHeadsetMarkup(frame.gear, pal.gear, pal.led, (1.2 * 208) / size, size >= 24, ids.h, pal.shade);
  if (lodFor(size) === "small") return [renderBodyMarkup(frame, pal, 0), headset + renderEyesMarkup(frame, pal)];
  const cheeks = frame.state === "error" ? "" : renderCheeksMarkup(eyeCenters(frame.eyes), frame.scale);
  return [
    renderPlushBodyMarkup(frame, pal, ids.goo, ids.gloss),
    renderSeamMarkup(frame.gear, pal.shade, Math.max(1, 115 / size)) + headset + cheeks + renderEyesMarkup(frame, pal),
  ];
}

const SCALE = 70;

const sizing = (size: number): Pick<SampleOptions, "scale" | "size" | "style"> =>
  lodFor(size) === "small" ? { scale: SCALE, size, style: { eyeScale: SMALL_EYE_BOOST } } : { scale: SCALE, size };

export function Tact({ state, size, animate = false, follow = false, label, className }: { state: BotState; size: number; animate?: boolean; follow?: boolean; label?: string; className?: string }) {
  const uid = useId().replace(/:/g, "");
  const ids = useMemo<Ids>(() => ({ gloss: `tact-gloss-${uid}`, goo: `tact-goo-${uid}`, h: `tact-h-${uid}` }), [uid]);
  const seed = useMemo(() => [...uid].reduce((h, c) => (Math.imul(h, 31) + c.charCodeAt(0)) | 0, 0), [uid]);
  const still = useMemo(() => layers(sampleBot({ state, time: seedPhase(seed), seed, ...sizing(size) }), ids, size), [state, ids, size, seed]);
  const svg = useRef<SVGSVGElement>(null);
  const gs = useRef<(SVGGElement | null)[]>([]);
  const anim = useRef({ track: startTrack(state), clock: seedPhase(seed), last: 0, running: false, size, seed, follow, fol: FOLLOW_REST, ptr: null as { x: number; y: number } | null, moved: 0, quiet: 0, pokeAt: -Infinity });
  anim.current.size = size;
  anim.current.follow = follow;

  const draw = () => {
    const a = anim.current;
    const html = layers(sampleBot({ ...trackOptions(a.track, a.clock), time: a.clock, seed: a.seed, look: followLook(a.fol), quiet: a.quiet, pokeAge: a.clock - a.pokeAt, ...sizing(a.size) }), ids, a.size);
    html.forEach((h, i) => {
      const g = gs.current[i];
      if (g) g.innerHTML = h;
    });
  };

  useLayoutEffect(() => {
    const a = anim.current;
    if (a.track.state === state) return;
    a.track = retarget(a.track, state, a.clock, { seed: a.seed });
    if (a.running) draw();
  });

  useEffect(() => {
    const el = svg.current;
    if (!animate || !el) return;
    const a = anim.current;
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
    let raf = 0;
    let seen = true;
    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      if (now - a.last < 1000 / (a.quiet > 0.99 ? QUIET_FPS : LOD_FPS[lodFor(a.size)]) - 2) return;
      const dt = Math.min((now - a.last) / 1000, MAX_DT);
      a.clock += dt;
      a.last = now;
      const on = a.follow && lodFor(a.size) === "large";
      a.quiet = on ? stepQuiet(a.quiet, now - a.moved, dt) : 0;
      if (on || a.fol.attention > 0) a.fol = stepFollow(a.fol, on ? pointerLook(a.ptr, el.getBoundingClientRect()) : null, dt);
      draw();
    };
    const run = () => {
      cancelAnimationFrame(raf);
      a.running = seen && !document.hidden && !reduce.matches;
      a.last = performance.now();
      if (a.running) raf = requestAnimationFrame(tick);
      else if (reduce.matches && a.fol.attention > 0) {
        a.fol = FOLLOW_REST;
        draw();
      }
    };
    a.moved = performance.now();
    const move = (e: PointerEvent) => {
      a.ptr = { x: e.clientX, y: e.clientY };
      a.moved = performance.now();
    };
    const away = (e: PointerEvent) => void (e.relatedTarget === null && (a.ptr = null));
    const blur = () => void (a.ptr = null);
    const io = new IntersectionObserver(([e]) => {
      seen = e.isIntersecting;
      run();
    });
    io.observe(el);
    reduce.addEventListener("change", run);
    document.addEventListener("visibilitychange", run);
    window.addEventListener("pointermove", move, { passive: true });
    document.addEventListener("pointerout", away);
    window.addEventListener("blur", blur);
    run();
    return () => {
      cancelAnimationFrame(raf);
      a.running = false;
      io.disconnect();
      reduce.removeEventListener("change", run);
      document.removeEventListener("visibilitychange", run);
      window.removeEventListener("pointermove", move);
      document.removeEventListener("pointerout", away);
      window.removeEventListener("blur", blur);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [animate, ids]);

  return (
    <svg
      ref={svg}
      width={size}
      height={size}
      viewBox="-104 -116 208 208"
      fill="none"
      className={cn("shrink-0 overflow-visible", className)}
      onPointerDown={follow ? () => void (anim.current.pokeAt = anim.current.clock) : undefined}
      {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })}
    >
      <defs>
        <radialGradient id={ids.gloss} cx="55%" cy="32%" r="65%">
          <stop offset="0%" stopColor="#ffffff" stopOpacity="0.28" />
          <stop offset="55%" stopColor="#ffffff" stopOpacity="0" />
          <stop offset="86%" style={{ stopColor: getPalette(state).shade }} stopOpacity="0.26" />
          <stop offset="100%" style={{ stopColor: state === "error" ? "var(--tact-lit-muted)" : "var(--tact-lit)" }} stopOpacity="0.45" />
        </radialGradient>
        <filter id={ids.goo} x="-40%" y="-40%" width="180%" height="180%" colorInterpolationFilters="sRGB">
          <feGaussianBlur in="SourceGraphic" stdDeviation="5.5" result="blur" />
          <feColorMatrix in="blur" mode="matrix" values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 22 -9" result="goo" />
          <feComposite in="SourceGraphic" in2="goo" operator="atop" result="body" />
          <feTurbulence type="fractalNoise" baseFrequency="0.75" numOctaves="2" seed="7" result="fur" />
          <feDisplacementMap in="body" in2="fur" scale="2.2" xChannelSelector="R" yChannelSelector="G" />
        </filter>
      </defs>
      {still.map((h, i) => (
        <g key={i} ref={(g) => void (gs.current[i] = g)} dangerouslySetInnerHTML={{ __html: h }} />
      ))}
    </svg>
  );
}

export function TactWorking({ children, className }: { children: React.ReactNode; className?: string }) {
  const slow = useElapsed(null, true) > FILLER_AFTER_MS;
  return (
    <p className={cn("m-0 flex items-center gap-1.5 text-xs text-muted-foreground", className)} role="status">
      <Tact size={20} state="writing" animate />
      <span>
        {children}
        {slow && ` · ${fillerFor(3)}`}
      </span>
    </p>
  );
}
