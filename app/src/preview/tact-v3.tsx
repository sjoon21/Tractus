// 택트 v3 시안 (개발 서버 /tact-lab.html 전용, 버릴 수 있는 스파이크). 엔진(app/src/tact)이 만든 프레임 위에 리서치(scratchpad botref2/report.md)의
// 재질과 몸 연기를 얹어 본다. 앱 엔진은 건드리지 않는다.
// - 재질: 안쪽 깊이 그라디언트(userSpaceOnUse, 가장자리 그늘 포함), 시선을 따라가는 반사광 + 반짝점, 위 테두리 빛(InsetPass 기법), 바닥 빛(caustic)
// - 출렁임: 상태가 바뀌거나 놀라면 Rayleigh 2차 모드(감쇠 진동) 한 번
// - 스피너(lab 단추, thinking 얼굴은 엔진 그대로): 몸이 갈라져 4방울 스피너가 된다. 질량 보존 r_core = √(1 − Σrᵢ²), 90°씩 650ms 스프링(ζ 0.6, k 200: M3 LoadingIndicator 리듬)
// - done: 방울이 튀어 나갔다 다시 합쳐진다. error: 바닥 쪽으로 녹아 처지고 방울이 떨어진다. 놀람: 눈이 1.5배로 튀어 커진다
// - ≤20px thinking: 몸 둘레를 도는 혜성 꼬리(OctopSpinner 기법)
import { useEffect, useId, useMemo, useRef } from "react";
import { FOLLOW_REST, followLook, pointerLook, stepFollow } from "@/tact/follow";
import { SMALL_EYE_BOOST, getPalette, lodFor, retarget, sampleBot, startTrack, trackOptions } from "@/tact/engine";
import type { BotFrame, BotState } from "@/tact/types";

const SCALE = 70;
const TAU = Math.PI * 2;
const r2 = (n: number) => Math.round(n * 100) / 100;

type Spring = { x: number; v: number };
function spring(s: Spring, target: number, dt: number, k: number, z: number) {
  const c = 2 * z * Math.sqrt(k);
  const n = Math.ceil(dt / 0.008);
  for (let i = 0; i < n; i++) {
    s.v += (k * (target - s.x) - c * s.v) * (dt / n);
    s.x += s.v * (dt / n);
  }
}

const translateOf = (m: string) => {
  const n = (m.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
  return [n[4] ?? 0, n[5] ?? 0] as const;
};

/** 갈라진 방울이 같은 부피를 나눠 가진다: 몸 반지름 비율 */
const coreFor = (split: number, n: number, r: number) => Math.sqrt(Math.max(0.2, 1 - split * n * r * r));

type Anim = {
  track: ReturnType<typeof startTrack>;
  clock: number;
  last: number;
  state: BotState;
  split: Spring;
  ang: Spring & { target: number; next: number };
  eye: Spring;
  melt: Spring;
  rippleAt: number;
  rippleAmp: number;
  splashAt: number;
  surpriseUntil: number;
  spin: boolean;
  fol: typeof FOLLOW_REST;
  ptr: { x: number; y: number } | null;
};

function markup(f: BotFrame, a: Anim, ids: { goo: string; uid: string }, small: boolean) {
  const pal = getPalette(f.state);
  const R = SCALE;
  const cx = f.offX;
  const cy = f.offY;
  const age = a.clock - a.rippleAt;
  const rip = age >= 0 && age < 2 ? a.rippleAmp * Math.exp(-age / 0.35) * Math.sin(TAU * 3.2 * age) : 0;
  const m = Math.max(0, a.melt.x);
  const sx = (1 + rip) * (1 + 0.16 * m);
  const sy = (1 - rip) * (1 - 0.22 * m);
  const footY = cy + R * 0.95;
  const outer = `translate(${r2(cx)} ${r2(footY)}) scale(${r2(sx * 1000) / 1000} ${r2(sy * 1000) / 1000}) translate(${r2(-cx)} ${r2(-footY)})`;

  const N = 4;
  const ORB = 0.3;
  const split = Math.min(1, Math.max(0, a.split.x));
  const core = coreFor(split, N, ORB);
  const coreT = `translate(${r2(cx)} ${r2(cy)}) scale(${r2(core * 1000) / 1000}) translate(${r2(-cx)} ${r2(-cy)})`;
  const eyeK = a.eye.x;

  // 눈: 엔진 path + 크기 스프링. 몸이 줄면 눈도 같이 준다(엔진 빈틈 1번)
  const eyes = f.eyes
    .filter((e) => e.alpha > 0.02)
    .map((e) => {
      return `<g transform="${e.matrix} scale(${r2(eyeK * 1000) / 1000})" opacity="${r2(e.alpha)}"><path d="${e.d}" style="fill:${pal.eyeFill}"/></g>`;
    })
    .join("");
  // 스피너일 때 눈은 앞서 가는 방울 쪽을 조금 본다
  const look = split > 0.01 ? `translate(${r2(Math.cos(a.ang.x) * 6 * split)} ${r2(Math.sin(a.ang.x) * 4 * split)})` : "";
  const eyesG = `<g transform="${coreT} ${look}">${eyes}</g>`;

  if (small) {
    let comet = "";
    if (a.spin) {
      const th = a.clock * TAU * 1.1;
      for (let i = 0; i < 10; i++) {
        const t = th - i * 0.2;
        comet += `<circle cx="${r2(cx + Math.cos(t) * R * 1.22)}" cy="${r2(cy + Math.sin(t) * R * 1.22)}" r="${r2(R * 0.17 * (1 - i / 12))}" style="fill:var(--tact-glow-1)" opacity="${r2(1 - i / 10)}"/>`;
      }
    }
    return `${comet}<g transform="${outer}"><path d="${f.bodyPath}" style="fill:${pal.fill}"/>${eyesG}</g>`;
  }

  // 가운데에서 갈라져 도는 방울(엔진의 thinking 방울은 갈라지는 만큼 줄인다)
  const orbs: { x: number; y: number; r: number }[] = f.metaballs.map((o) => ({ ...o, r: o.r * (1 - split) })).filter((o) => o.r > 1.2);
  if (split > 0.01) {
    for (let i = 0; i < N; i++) {
      const t = a.ang.x + (i * TAU) / N;
      const pulse = 1 + 0.12 * Math.sin(a.clock * 9 + i * 1.7);
      orbs.push({ x: cx + Math.cos(t) * R * 1.02 * split, y: cy + Math.sin(t) * R * 1.02 * split, r: R * ORB * Math.sqrt(split) * pulse });
    }
  }
  const sAge = a.clock - a.splashAt;
  if (sAge >= 0 && sAge < 1.1) {
    // 튀어 나갔다(0.25초) 스프링처럼 돌아와 합쳐진다
    const out = sAge < 0.25 ? Math.sin((sAge / 0.25) * (Math.PI / 2)) : Math.exp(-(sAge - 0.25) * 5) * Math.cos((sAge - 0.25) * 7);
    for (let i = 0; i < 4; i++) {
      const t = -Math.PI / 2 + (i - 1.5) * 0.85;
      const d = R * (0.55 + 0.8 * Math.max(0, out));
      orbs.push({ x: cx + Math.cos(t) * d, y: cy + Math.sin(t) * d, r: R * 0.17 });
    }
  }
  if (m > 0.05) {
    for (let i = 0; i < 2; i++) {
      const p = (a.clock * 0.55 + i * 0.5) % 1;
      orbs.push({ x: cx + (i ? 0.32 : -0.26) * R, y: cy + R * (0.85 + p * 0.6 * m), r: R * 0.13 * (1 - p * 0.7) * m });
    }
  }

  const id = (s: string) => `${ids.uid}-${s}`;
  const gx = f.eyes.length ? (f.eyes.reduce((s, e) => s + translateOf(e.matrix)[0], 0) / f.eyes.length - cx) / (R * 0.5) : 0;
  const gy = f.eyes.length ? (f.eyes.reduce((s, e) => s + translateOf(e.matrix)[1], 0) / f.eyes.length - cy) / (R * 0.5) : 0;
  const hx = cx + R * (-0.3 + gx * 0.1);
  const hy = cy + R * (-0.46 + gy * 0.06);
  const defs =
    `<radialGradient id="${id("depth")}" gradientUnits="userSpaceOnUse" cx="${r2(cx - R * 0.18)}" cy="${r2(cy - R * 0.3)}" r="${r2(R * 1.4)}">` +
    `<stop offset="0" stop-color="#fff" stop-opacity="0.16"/><stop offset="0.45" stop-color="#fff" stop-opacity="0"/><stop offset="0.8" stop-color="#000" stop-opacity="0.16"/><stop offset="1" stop-color="#000" stop-opacity="0.34"/></radialGradient>` +
    `<radialGradient id="${id("spec")}"><stop offset="0" stop-color="#fff" stop-opacity="0.8"/><stop offset="0.55" stop-color="#fff" stop-opacity="0.22"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>` +
    `<linearGradient id="${id("rim")}" gradientUnits="userSpaceOnUse" x1="${r2(cx - R * 0.6)}" y1="${r2(cy - R)}" x2="${r2(cx + R * 0.3)}" y2="${r2(cy + R * 0.2)}"><stop offset="0" stop-color="#fff" stop-opacity="0.7"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient>` +
    `<radialGradient id="${id("caus")}"><stop offset="0" style="stop-color:var(--tact-glow-2)" stop-opacity="0.55"/><stop offset="1" style="stop-color:var(--tact-glow-2)" stop-opacity="0"/></radialGradient>` +
    `<clipPath id="${id("clip")}"><path d="${f.bodyPath}" transform="${coreT}"/>${orbs.map((o) => `<circle cx="${r2(o.x)}" cy="${r2(o.y)}" r="${r2(o.r)}"/>`).join("")}</clipPath>`;

  const fillTwice = (shape: string) => `${shape.replace("/>", ` style="fill:${pal.fill}"/>`)}${shape.replace("/>", ` fill="url(#${id("depth")})"/>`)}`;
  const body =
    `<g filter="url(#${ids.goo})"><g transform="${coreT}">${fillTwice(`<path d="${f.bodyPath}"/>`)}</g>` +
    orbs.map((o) => fillTwice(`<circle cx="${r2(o.x)}" cy="${r2(o.y)}" r="${r2(o.r)}"/>`)).join("") +
    `</g>`;
  const lit =
    `<g clip-path="url(#${id("clip")})">` +
    `<g transform="${coreT}"><path d="${f.bodyPath}" fill="none" stroke="url(#${id("rim")})" stroke-width="${r2(R * 0.05)}" opacity="0.8"/></g>` +
    (f.state === "error" ? "" : `<ellipse cx="${r2(cx + R * 0.06)}" cy="${r2(cy + R * 0.7 * core)}" rx="${r2(R * 0.4)}" ry="${r2(R * 0.12)}" fill="url(#${id("caus")})" opacity="0.5"/>`) +
    `<ellipse cx="${r2(hx)}" cy="${r2(hy)}" rx="${r2(R * 0.32 * core)}" ry="${r2(R * 0.17 * core)}" transform="rotate(-28 ${r2(hx)} ${r2(hy)})" fill="url(#${id("spec")})"/>` +
    `<circle cx="${r2(hx - R * 0.08)}" cy="${r2(hy - R * 0.03)}" r="${r2(R * 0.045)}" fill="#fff" opacity="0.85"/>` +
    `</g>`;
  return `<defs>${defs}</defs><g transform="${outer}">${body}${lit}${eyesG}</g>`;
}

/** surprise: 바뀔 때마다 놀람 한 번, spin: 몸이 갈라지는 스피너(lab 단추). 192px는 v2처럼 포인터를 따라본다 */
export function TactV3({ state, size, surprise = 0, spin = false, label }: { state: BotState; size: number; surprise?: number; spin?: boolean; label?: string }) {
  const uid = useId().replace(/:/g, "");
  const ids = useMemo(() => ({ goo: `v3-goo-${uid}`, uid: `v3-${uid}` }), [uid]);
  const small = lodFor(size) === "small";
  const g = useRef<SVGGElement>(null);
  const a = useRef<Anim>({
    track: startTrack(state),
    clock: 0,
    last: 0,
    state,
    split: { x: 0, v: 0 },
    ang: { x: 0, v: 0, target: 0, next: 0 },
    eye: { x: 1, v: 0 },
    melt: { x: 0, v: 0 },
    rippleAt: -10,
    rippleAmp: 0,
    splashAt: -10,
    surpriseUntil: -10,
    spin,
    fol: FOLLOW_REST,
    ptr: null,
  });
  a.current.spin = spin;
  const svg = useRef<SVGSVGElement>(null);

  useEffect(() => {
    const s = a.current;
    if (s.state === state) return;
    s.track = retarget(s.track, state, s.clock, { seed: 3 });
    s.state = state;
    s.rippleAt = s.clock;
    s.rippleAmp = 0.06;
    if (state === "done") s.splashAt = s.clock + 0.05;
  }, [state]);

  useEffect(() => {
    if (!surprise) return;
    const s = a.current;
    s.surpriseUntil = s.clock + 1.4;
    s.rippleAt = s.clock;
    s.rippleAmp = 0.1;
  }, [surprise]);

  useEffect(() => {
    let raf = 0;
    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      const s = a.current;
      const dt = s.last ? Math.min((now - s.last) / 1000, 0.064) : 0.016;
      s.last = now;
      s.clock += dt;
      const loading = s.spin;
      spring(s.split, loading ? 1 : 0, dt, 90, 0.75);
      if (loading && s.clock >= s.ang.next) {
        s.ang.target += Math.PI / 2;
        s.ang.next = s.clock + 0.65;
      }
      spring(s.ang, s.ang.target, dt, 200, 0.6);
      spring(s.eye, s.clock < s.surpriseUntil ? 1.5 : loading ? 0.9 : 1, dt, 260, 0.38);
      spring(s.melt, s.state === "error" ? 1 : 0, dt, 30, 0.9);
      const el = svg.current;
      if (lodFor(size) === "large" && el) s.fol = stepFollow(s.fol, pointerLook(s.ptr, el.getBoundingClientRect()), dt);
      const f = sampleBot({ ...trackOptions(s.track, s.clock), time: s.clock, seed: 3, look: followLook(s.fol), scale: SCALE, size, ...(small ? { style: { eyeScale: SMALL_EYE_BOOST } } : {}) });
      if (g.current) g.current.innerHTML = markup(f, s, ids, small);
    };
    raf = requestAnimationFrame(tick);
    const move = (e: PointerEvent) => void (a.current.ptr = { x: e.clientX, y: e.clientY });
    const away = (e: PointerEvent) => void (e.relatedTarget === null && (a.current.ptr = null));
    window.addEventListener("pointermove", move, { passive: true });
    document.addEventListener("pointerout", away);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("pointermove", move);
      document.removeEventListener("pointerout", away);
    };
  }, [ids, size, small]);

  return (
    <svg ref={svg} width={size} height={size} viewBox="-100 -100 200 200" fill="none" className="shrink-0 overflow-visible" role="img" aria-label={label}>
      <defs>
        <filter id={ids.goo} x="-60%" y="-60%" width="220%" height="220%" colorInterpolationFilters="sRGB">
          <feGaussianBlur in="SourceGraphic" stdDeviation="5.5" result="blur" />
          <feColorMatrix in="blur" mode="matrix" values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 22 -9" result="goo" />
          <feComposite in="SourceGraphic" in2="goo" operator="atop" />
        </filter>
      </defs>
      <g ref={g} />
    </svg>
  );
}
