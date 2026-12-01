// 택트 전후 비교 (개발 서버 전용, `pnpm dev` → /tact-lab.html). 왼쪽은 얼려 둔 v1(./tact-v1), 오른쪽은 지금 앱의 Tact(app/src/tact)다.
// 같은 상태·시나리오를 두 쪽에 동시에 넣어 16·36·192px, 라이트·다크로 본다. 빌드(index.html)에는 들어가지 않는다
import "pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css";
import "../theme.css";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Button } from "@/components/ui/button";
import { Tact } from "@/components/ui/tact";
import type { BotState } from "../tact/types";
import { Tact as TactV1 } from "./tact-v1/tact";
import { TactV3 } from "./tact-v3";

const STATES: BotState[] = ["idle", "retrieve", "thinking", "writing", "done", "error"];
const SIZES = [16, 36, 192];

type Step = [BotState, number];
// 질문 흐름은 bot-lab의 질문 시퀀스와 같은 길이다(starting=thinking, actions.ts ASK_FACE)
const SCENARIOS: Record<string, Step[]> = {
  "빠른 연타 (0.1초)": [["retrieve", 100], ["thinking", 100], ["writing", 2000], ["idle", 0]],
  "질문 흐름 (starting→retrieve→answer→done)": [["thinking", 1100], ["retrieve", 1800], ["writing", 2200], ["done", 2200], ["idle", 0]],
  "오류": [["thinking", 1200], ["error", 3000], ["idle", 0]],
  "idle 60초": [["idle", 60000]],
};

function Lab() {
  const [dark, setDark] = useState(() => new URLSearchParams(location.search).get("theme") === "dark" || (!location.search.includes("theme=") && matchMedia("(prefers-color-scheme: dark)").matches)); // ?theme=light|dark: 스크린샷용
  const [state, setState] = useState<BotState>("idle");
  const [scene, setScene] = useState<{ name: string; until: number } | null>(null);
  const [left, setLeft] = useState(0);
  const [surprise, setSurprise] = useState(0);
  const [spin, setSpin] = useState(false);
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
      <div className="mx-auto flex max-w-[1500px] flex-col gap-5 px-4 py-6 text-[13px]">
        <header className="flex flex-wrap items-center gap-2">
          <h1 className="m-0 mr-auto text-[17px] font-semibold">택트 비교 (v1 ↔ v2 ↔ v3 시안)</h1>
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
            놀람 (v3만)
          </Button>
          <Button size="sm" variant={spin ? "default" : "secondary"} onClick={() => setSpin((v) => !v)}>
            스피너 {spin ? "끄기" : "켜기"} (v3만)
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
        <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
          {(
            [
              ["v1 (고정본)", TactV1],
              ["v2 (app/src/tact)", Tact],
              ["v3 시안 (재질·몸 연기)", TactV3],
            ] as const
          ).map(([title, Face]) => (
            <section key={title} className="flex flex-col gap-3 rounded-lg border border-border bg-card p-4">
              <h2 className="m-0 text-sm font-semibold">{title}</h2>
              <div className="flex items-end gap-6">
                {SIZES.slice(0, 2).map((n) => (
                  <figure key={n} className="m-0 flex flex-col items-center gap-1.5">
                    {Face === TactV3 ? <TactV3 state={state} size={n} surprise={surprise} spin={spin} label={`${title} ${n}px`} /> : <Face state={state} size={n} animate label={`${title} ${n}px`} />}
                    <figcaption className="text-[11px] text-subtle-foreground">{n}px</figcaption>
                  </figure>
                ))}
              </div>
              <div className="flex h-[280px] items-center justify-center rounded-md bg-muted">
                {Face === TactV3 ? <TactV3 state={state} size={SIZES[2]} surprise={surprise} spin={spin} label={`${title} 192px`} /> : Face === Tact ? <Tact state={state} size={SIZES[2]} animate follow label={`${title} 192px`} /> : <Face state={state} size={SIZES[2]} animate label={`${title} 192px`} />}
              </div>
            </section>
          ))}
        </div>
        <p className="m-0 font-mono text-xs text-muted-foreground">
          v1은 따라보지 않는다. v2·v3 192px는 포인터를 따라본다. v3: 스피너는 단추로(thinking 얼굴은 엔진 그대로), done = 튀었다 합쳐짐, error = 녹아내림, 상태가 바뀌면 출렁임, 스피너의 16px는 혜성 꼬리
        </p>
      </div>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<Lab />);
