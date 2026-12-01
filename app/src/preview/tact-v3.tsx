// 택트 v3 시안 (개발 서버 /tact-lab.html 전용, 버릴 수 있는 스파이크). 엔진(app/src/tact)이 만든 프레임 위에 리서치(scratchpad botref2/report.md)의
// 재질과 몸 연기를 얹어 본다. 앱 엔진은 건드리지 않는다.
// - 재질: 안쪽 깊이 그라디언트(userSpaceOnUse, 가장자리 그늘 포함), 시선을 따라가는 반사광 + 반짝점, 위 테두리 빛(InsetPass 기법), 바닥 빛(caustic)
// - 출렁임: 상태가 바뀌거나 놀라면 Rayleigh 2차 모드(감쇠 진동) 한 번
// - 스피너(lab 단추, thinking 얼굴은 엔진 그대로): 몸이 갈라져 4방울 스피너가 된다. 질량 보존 r_core = √(1 − Σrᵢ²), 90°씩 650ms 스프링(ζ 0.6, k 200: M3 LoadingIndicator 리듬)
// - done: 방울이 튀어 나갔다 다시 합쳐진다. error: 바닥 쪽으로 녹아 처지고 방울이 떨어진다. 놀람: 눈이 1.5배로 튀어 커진다
// - ≤20px 스피너: 몸 둘레를 도는 혜성 꼬리(OctopSpinner 기법)
// 웹 리서치 2차(2026-12-01) 3가지:
// 1) Vector식 시선: 눈이 옮겨 가는 동안만 세로로 눌리고(최대 0.75) 오른쪽 눈이 늦게 따라온다(2차 동역학 f 9 vs 6). 위를 보면 ×1.05, 아래는 ×0.9.
//    큰 시선 이동에는 40% 확률로 깜빡임을 겹친다(gaze–blink coupling)
// 2) 2차 동역학(t3ssel8r: k1 = ζ/πf, k2 = 1/(2πf)², k3 = rζ/2πf) 하나로 몸 자세·방울 뒤따라오기를 움직인다. 상태마다 (f, ζ, r):
//    done은 ζ 0.35로 통통 튀고, error는 r −1.2로 반대쪽으로 한 번 움찔(예비동작)한 뒤 처진다. retrieve·thinking 들어가기 전 0.16초 멈칫(Buck × Notion AI)
// 3) 눈꺼풀(pycozmo식): 위·아래 눈꺼풀의 높이·각도·휘어짐으로 표정(집중·갸웃·처짐·졸린 듯 쓰기)을 만든다. 눈 모양 안에서만 보이게 자른다
import { useEffect, useId, useMemo, useRef } from "react";
import { FOLLOW_REST, followLook, pointerLook, stepFollow } from "@/tact/follow";
import { SMALL_EYE_BOOST, getPalette, lodFor, retarget, sampleBot, startTrack, trackOptions } from "@/tact/engine";
import type { BotFrame, BotState } from "@/tact/types";

const SCALE = 70;
const TAU = Math.PI * 2;
const r2 = (n: number) => Math.round(n * 100) / 100;

/** 2차 동역학(t3ssel8r): f 빠르기(Hz), z 감쇠, r 반응(<0이면 예비동작, >1이면 앞서 나감). semi-implicit Euler, k2 하한으로 dt가 튀어도 안정 */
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

// 상태별 몸 자세(세로 늘임)와 2차 동역학 값
const POSE: Record<BotState, { sy: number; f: number; z: number; r: number }> = {
  idle: { sy: 1, f: 2, z: 0.7, r: 0 },
  retrieve: { sy: 0.97, f: 3, z: 0.8, r: 0 },
  thinking: { sy: 1.05, f: 1.6, z: 0.9, r: 0 },
  writing: { sy: 0.96, f: 3, z: 0.7, r: 0 },
  done: { sy: 1, f: 2.6, z: 0.35, r: 0 },
  error: { sy: 0.9, f: 2.2, z: 0.55, r: -1.2 },
};

// 눈꺼풀: [왼눈, 오른눈] 위(높이 0..1·각도°·휘어짐), 아래(높이·휘어짐). 각도는 +면 안쪽 끝이 내려간다(집중), −면 안쪽이 올라간다(처짐)
type Lid = { up: number; ang: number; bend: number; low: number; lowBend: number };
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
/** 눈 path 상자 [x0, x1, y0, y1] */
function bbox(d: string) {
  const n = nums(d);
  const xs = n.filter((_, i) => i % 2 === 0);
  const ys = n.filter((_, i) => i % 2 === 1);
  return [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)] as const;
}

/** 눈 하나의 눈꺼풀(눈 좌표). 몸 색으로 덮고 눈 모양 안에서만 보인다 */
function lids(d: string, lid: Lid, side: number, fill: string, clipId: string) {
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
  return out ? `<clipPath id="${clipId}"><path d="${d}"/></clipPath><g clip-path="url(#${clipId})" style="fill:${fill}">${out}</g>` : "";
}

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
  pending: { state: BotState; at: number } | null;
  body: Sod;
  orbs: Sod[][];
  eyes: Sod[][];
  lid: [Lid, Lid];
  blinkAt: number;
  saccades: number;
  g0: number | null;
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
  const ps = a.body.y;
  const sx = ((1 + rip) * (1 + 0.16 * m)) / Math.sqrt(ps);
  const sy = (1 - rip) * (1 - 0.22 * m) * ps;
  const footY = cy + R * 0.95;
  const outer = `translate(${r2(cx)} ${r2(footY)}) scale(${r2(sx * 1000) / 1000} ${r2(sy * 1000) / 1000}) translate(${r2(-cx)} ${r2(-footY)})`;

  const N = 4;
  const ORB = 0.3;
  const split = Math.min(1, Math.max(0, a.split.x));
  const core = coreFor(split, N, ORB);
  const coreT = `translate(${r2(cx)} ${r2(cy)}) scale(${r2(core * 1000) / 1000}) translate(${r2(-cx)} ${r2(-cy)})`;
  const eyeK = a.eye.x;

  // 눈: 엔진 path + 크기 스프링 + Vector식 시선 + 눈꺼풀. 몸이 줄면 눈도 같이 준다(엔진 빈틈 1번)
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
      const side = ex < cx ? 1 : -1;
      const lid = eyeK > 1.2 ? L() : a.lid[i]!;
      const shut = { ...lid, up: Math.max(lid.up, blink * 1.05) };
      return `<g transform="matrix(${n.slice(0, 4).join(" ")} ${r2(ex)} ${r2(ey)}) scale(${r2(kx * 1000) / 1000} ${r2(ky * 1000) / 1000})" opacity="${r2(e.alpha)}"><path d="${e.d}" style="fill:${pal.eyeFill}"/>${lids(e.d, shut, side, pal.fill, `${ids.uid}-ec${i}`)}</g>`;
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
  const orbs: { x: number; y: number; r: number }[] = f.metaballs
    .map((o, i) => ({ x: a.orbs[i]?.[0]!.y ?? o.x, y: a.orbs[i]?.[1]!.y ?? o.y, r: o.r * (1 - split) }))
    .filter((o) => o.r > 1.2);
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
    pending: null,
    body: new Sod(POSE[state].f, POSE[state].z, POSE[state].r, POSE[state].sy),
    orbs: [],
    eyes: [],
    lid: [{ ...LIDS[state][0] }, { ...LIDS[state][1] }],
    blinkAt: -10,
    saccades: 0,
    g0: null,
    fol: FOLLOW_REST,
    ptr: null,
  });
  a.current.spin = spin;
  const svg = useRef<SVGSVGElement>(null);

  useEffect(() => {
    const s = a.current;
    if ((s.pending?.state ?? s.state) === state) return;
    // 찾기·생각에 들어가기 전에 0.16초 멈칫한다(숨을 들이쉬듯 살짝 움츠림)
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
    let raf = 0;
    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      const s = a.current;
      const dt = s.last ? Math.min((now - s.last) / 1000, 0.064) : 0.016;
      s.last = now;
      s.clock += dt;
      if (s.pending && s.clock >= s.pending.at) {
        const next = s.pending.state;
        s.pending = null;
        s.track = retarget(s.track, next, s.clock, { seed: 3 });
        s.state = next;
        s.rippleAt = s.clock;
        s.rippleAmp = 0.06;
        if (next === "done") s.splashAt = s.clock + 0.05;
        const p = POSE[next];
        s.body.set(p.f, p.z, p.r);
      }
      s.body.step(dt, s.pending ? 0.95 : POSE[s.state].sy);
      const k = 1 - Math.exp(-dt * 10);
      LIDS[s.state].forEach((want, i) => LID_KEYS.forEach((key) => (s.lid[i]![key] += (want[key] - s.lid[i]![key]) * k)));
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
      if (s.g0 === null && f.eyes.length) s.g0 = (f.eyes.reduce((t, e) => t + translateOf(e.matrix)[1], 0) / f.eyes.length - f.offY) / SCALE;
      // 방울은 하나씩 조금씩 늦게 따라온다(개수가 바뀌면 그 자리에서 다시 시작)
      if (s.orbs.length !== f.metaballs.length) s.orbs = f.metaballs.map((o, i) => [new Sod(3.2 - i * 0.5, 0.45, 0, o.x), new Sod(3.2 - i * 0.5, 0.45, 0, o.y)]);
      f.metaballs.forEach((o, i) => (s.orbs[i]![0]!.step(dt, o.x), s.orbs[i]![1]!.step(dt, o.y)));
      // 두 눈: 오른눈이 늦게 따라온다. 빠르게 옮겨 가면 가끔 깜빡임을 겹친다
      if (s.eyes.length !== f.eyes.length) s.eyes = f.eyes.map((e, i) => translateOf(e.matrix).map((v) => new Sod(i ? 6 : 9, 0.8, 0, v)));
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
        else s.blinkAt = s.clock - 0.9; // 이번 이동은 건너뛰되 곧바로 다시 세지 않게
      }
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
