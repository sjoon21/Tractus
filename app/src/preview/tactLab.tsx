// 택트 v4 시안 (개발 서버 전용, `pnpm dev` → /tact-lab.html). 액체 택트(components/ui/tact-liquid.tsx, 몸은 tact/liquid.ts). v1·v2·v3 비교 열은 소유자 결정(2026-12-01)으로 뺐다
// 상태·시나리오를 16·36·192px, 라이트·다크로 본다. 빌드(index.html)에는 들어가지 않는다
import "pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css";
import "../theme.css";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Button } from "@/components/ui/button";
import type { BotState } from "../tact/types";
import { Tact } from "@/components/ui/tact";
import { TactLiquid } from "@/components/ui/tact-liquid";

const STATES: BotState[] = ["idle", "retrieve", "thinking", "writing", "done", "error"];
const TACT_SIZES = [16, 20, 24, 36];

type Step = [BotState, number];
// 질문 흐름은 bot-lab의 질문 시퀀스와 같은 길이다(starting=thinking, actions.ts ASK_FACE)
const SCENARIOS: Record<string, Step[]> = {
  "빠른 연타 (0.1초)": [["retrieve", 100], ["thinking", 100], ["writing", 2000], ["idle", 0]],
  "질문 흐름 (starting→retrieve→answer→done)": [["thinking", 1100], ["retrieve", 1800], ["writing", 2200], ["done", 1200], ["idle", 0]],
  "오류": [["thinking", 1200], ["error", 3000], ["idle", 0]],
  "idle 60초": [["idle", 60000]],
};

function Lab() {
  const [dark, setDark] = useState(() => new URLSearchParams(location.search).get("theme") === "dark" || (!location.search.includes("theme=") && matchMedia("(prefers-color-scheme: dark)").matches)); // ?theme=light|dark: 스크린샷용
  const [state, setState] = useState<BotState>("idle");
  const [scene, setScene] = useState<{ name: string; until: number } | null>(null);
  const [left, setLeft] = useState(0);
  const [surprise, setSurprise] = useState(0);
  const timers = useRef<number[]>([]);

  useEffect(() => void (document.documentElement.dataset.theme = dark ? "dark" : "light"), [dark]);
  useEffect(() => {
    if (!scene) return;
    const id = setInterval(() => setLeft(Math.max(0, scene.until - Date.now())), 100);
    return () => clearInterval(id);
  }, [scene]);

  const stop = () => {
    timers.current.forEach(clearTimeout);
    timers.current = [];
  };
  const pick = (s: BotState) => {
    stop();
    setScene(null);
    setState(s);
  };
  const play = (name: string) => {
    stop();
    let at = 0;
    for (const [s, ms] of SCENARIOS[name]) {
      timers.current.push(window.setTimeout(() => setState(s), at));
      at += ms;
    }
    timers.current.push(window.setTimeout(() => setScene(null), at));
    setScene({ name, until: Date.now() + at });
  };

  return (
    <div className="min-h-screen bg-background text-foreground">
      <div className="mx-auto flex max-w-[900px] flex-col gap-5 px-4 py-6 text-[13px]">
        <header className="flex flex-wrap items-center gap-2">
          <h1 className="m-0 mr-auto text-[17px] font-semibold">택트 v4 시안</h1>
          <Button size="sm" variant="outline" onClick={() => setDark((d) => !d)}>
            {dark ? "라이트로" : "다크로"}
          </Button>
        </header>
        <div className="flex flex-wrap gap-1.5">
          {STATES.map((s) => (
            <Button key={s} size="sm" variant={state === s && !scene ? "default" : "outline"} onClick={() => pick(s)}>
              {s}
            </Button>
          ))}
          <Button size="sm" variant="secondary" onClick={() => setSurprise((n) => n + 1)}>
            놀람
          </Button>

        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {Object.keys(SCENARIOS).map((n) => (
            <Button key={n} size="sm" variant={scene?.name === n ? "default" : "secondary"} onClick={() => play(n)}>
              {n}
            </Button>
          ))}
          <span className="ml-2 font-mono text-xs text-muted-foreground">
            지금: {state}
            {scene && ` · ${scene.name} · 남은 ${(left / 1000).toFixed(1)}초`}
          </span>
        </div>
        <section className="flex flex-col gap-3 rounded-lg border border-border bg-card p-4">
          <h2 className="m-0 text-sm font-semibold">작은·보통 택트 (SVG · Dock 60px 원 포함)</h2>
          <div className="flex flex-wrap items-end gap-6">
            {TACT_SIZES.map((n) => (
              <figure key={n} className="m-0 flex flex-col items-center gap-1.5">
                <Tact state={state} size={n} animate label={`택트 ${n}px`} />
                <figcaption className="text-[11px] text-subtle-foreground">{n}px</figcaption>
              </figure>
            ))}
            <figure className="m-0 flex flex-col items-center gap-1.5">
              <div className="grid size-15 place-items-center rounded-full border border-border bg-card p-0.5 shadow-pop">
                <span className="grid size-full place-items-center rounded-full bg-card">
                  <Tact state={state} size={56} animate label="Dock 56px" />
                </span>
              </div>
              <figcaption className="text-[11px] text-subtle-foreground">Dock 60px 원 (56px)</figcaption>
            </figure>
          </div>
        </section>
        <section className="flex flex-col gap-3 rounded-lg border border-border bg-card p-4">
          <h2 className="m-0 text-sm font-semibold">홈 큰 택트 (WebGL2 털 인형 · SVG 대체 비교)</h2>
          <div className="flex flex-wrap items-center justify-center gap-10 rounded-md bg-muted py-10">
            <figure className="m-0 flex flex-col items-center gap-2">
              <TactLiquid state={state} size={128} surprise={surprise} gl={false} label="SVG 대체 128px" />
              <figcaption className="text-[11px] text-subtle-foreground">128px (SVG 대체)</figcaption>
            </figure>
            <figure className="m-0 flex flex-col items-center gap-2">
              <TactLiquid state={state} size={192} surprise={surprise} follow label="WebGL2 192px" />
              <figcaption className="text-[11px] text-subtle-foreground">192px (WebGL2 · 눌러서 반응)</figcaption>
            </figure>
          </div>
        </section>
        <p className="m-0 font-mono text-xs text-muted-foreground">
          홈 큰 택트는 WebGL2 털 인형 셰이더(실패하면 SVG), 작은·Dock 택트는 SVG. 192px는 포인터를 따라보고 누르면 통 튀기·간지럼·놀람·윙크(5연타 뾰로통)로 반응한다
        </p>
      </div>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<Lab />);
