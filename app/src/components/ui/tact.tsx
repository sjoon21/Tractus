// 택트(Tact) 얼굴: 앱의 AI 입구·상태를 보이는 봇 캐릭터 (docs/design/tact.md). 엔진은 app/src/tact/.
// 첫 그림은 time 0 프레임이라 SSR·멈춘 자리에도 몸과 눈이 보인다. `animate`일 때만 rAF로 움직이고,
// '동작 줄이기'·숨은 창·화면 밖이면 멈춘다. 상태가 바뀌면 0.42초 동안 섞는다(섞는 도중이면 보이는 모습을 얼려 거기서 이어 섞는다).
// 시계는 ref에서 이어 가고 0으로 돌리지 않는다. 한 프레임은 0.064초까지만 세어 숨은 창에서 돌아와도 튀지 않는다.
// seed는 useId에서 만들고 시계는 seed 위상에서 시작한다. 그래서 Dock과 답변 얼굴이 함께 깜빡이지 않는다.
// 크기별 단계(lodFor): ≤20px는 몸 path·눈·깜빡임만(눈 1.5배) 30fps, 24–64px는 전부 30fps, ≥96px는 전부 60fps
// `follow`는 큰 단계(≥96px)에서만 포인터를 따라본다(follow.ts). 움직일 때만 돌므로 '동작 줄이기'에서는 꺼진다.
// follow일 때 누르면 한 번 통 튀고, 포인터가 20초 없으면 조용해진다(숨쉬기·깜빡임만, 30fps). 홈 자리(docs/design/tact.md)
import { useEffect, useId, useLayoutEffect, useMemo, useRef } from "react";
import { LOD_FPS, SMALL_EYE_BOOST, getPalette, lodFor, renderBodyMarkup, renderEyesMarkup, renderPlushBodyMarkup, retarget, sampleBot, startTrack, trackOptions } from "@/tact/engine";
import { eyeCenters, renderCheeksMarkup, renderHeadsetMarkup, renderInnerEarsMarkup, renderSeamMarkup } from "@/tact/gear";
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
  // 귀·꼬리는 몸 모양 안에(털), 헤드셋은 몸 위(눈 층)에. 작은 크기에서도 머리띠가 1.2px보다 가늘어지지 않게 한다
  const headset = renderHeadsetMarkup(frame.gear, pal.gear, pal.led, (1.2 * 208) / size, size >= 24, ids.h);
  if (lodFor(size) === "small") return [renderBodyMarkup(frame, pal, (0.6 * 208) / size), headset + renderEyesMarkup(frame, pal)];
  const cheeks = frame.state === "error" ? "" : renderCheeksMarkup(eyeCenters(frame.eyes), frame.scale);
  return [
    renderPlushBodyMarkup(frame, pal, ids.goo, ids.gloss),
    renderInnerEarsMarkup(frame.gear, frame.state === "error") + renderSeamMarkup(frame.gear, pal.line, Math.max(1, 115 / size)) + headset + cheeks + renderEyesMarkup(frame, pal),
  ];
}

// 몸을 상자의 약 70%로 키운다(엔진 기본 56%는 36px에서도 작아 보였다). 찾기 링은 상자 밖으로 조금 넘친다(overflow visible)
const SCALE = 70;

const sizing = (size: number): Pick<SampleOptions, "scale" | "size" | "style"> =>
  lodFor(size) === "small" ? { scale: SCALE, size, style: { eyeScale: SMALL_EYE_BOOST } } : { scale: SCALE, size };

/** className: 상자 크기를 CSS로 바꿀 때(홈은 창 폭마다). 단계(lodFor)는 size로 정한다 */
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

  // 시간은 0으로 돌리지 않고 앞 상태에서 섞는다. React가 방금 넣은 time 0 그림이 보이지 않게 칠하기 전에 다시 그린다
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
      // 2ms 여유: rAF 간격이 16.6ms로 흔들려도 60fps가 30fps로 떨어지지 않는다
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
        // 멈춘 얼굴이 포인터 쪽을 본 채로 남지 않게 한다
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
    // draw는 ref와 ids만 읽는다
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
        <radialGradient id={ids.gloss} cx="35%" cy="28%" r="55%">
          <stop offset="0%" stopColor="#ffffff" stopOpacity="0.16" />
          <stop offset="55%" stopColor="#ffffff" stopOpacity="0" />
          <stop offset="100%" stopColor="#000000" stopOpacity="0.26" />
        </radialGradient>
        <filter id={ids.goo} x="-40%" y="-40%" width="180%" height="180%" colorInterpolationFilters="sRGB">
          <feGaussianBlur in="SourceGraphic" stdDeviation="5.5" result="blur" />
          <feColorMatrix in="blur" mode="matrix" values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 22 -9" result="goo" />
          <feComposite in="SourceGraphic" in2="goo" operator="atop" result="body" />
          <feMorphology in="goo" operator="dilate" radius={Math.max(1, 115 / size)} result="thick" />
          <feFlood style={{ floodColor: getPalette(state).line }} result="ink" />
          <feComposite in="ink" in2="thick" operator="in" result="line" />
          <feMerge result="inked">
            <feMergeNode in="line" />
            <feMergeNode in="body" />
          </feMerge>
          <feTurbulence type="fractalNoise" baseFrequency="0.6" numOctaves="2" seed="7" result="fur" />
          <feDisplacementMap in="inked" in2="fur" scale="1.2" xChannelSelector="R" yChannelSelector="G" />
        </filter>
      </defs>
      {still.map((h, i) => (
        <g key={i} ref={(g) => void (gs.current[i] = g)} dangerouslySetInnerHTML={{ __html: h }} />
      ))}
    </svg>
  );
}

/** 요약·회의록·노트 완성의 "만드는 중" 줄: 쓰는 얼굴 + 원래 문장, 4초가 지나면 가벼운 한마디를 붙인다 (WORDS.md §4.33). 질문이 아니라 `질문이 꽤 넓네요`는 쓰지 않는다 */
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
