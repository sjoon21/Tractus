import { useEffect, useRef } from "react";
import { cn } from "@/components/ui/utils";
import { t } from "./i18n";

const BARS_PER_SEC = 14;
const BAR = 2;
const PITCH = 5;
const DELAY = 0.3;
const FLOOR = 0.05;
const KEEP_SEC = 30;

export type Sample = { at: number; v: number };

const QUIET_DB = -55;
const LOUD_DB = -15;

export const levelHeight = (db: number | null): number =>
  db === null ? FLOOR : Math.max(FLOOR, Math.min(1, (db - QUIET_DB) / (LOUD_DB - QUIET_DB)));

export function barJitter(k: number): number {
  const x = Math.sin(k * 12.9898) * 43758.5453;
  return 0.5 + 0.5 * (x - Math.floor(x));
}

export function waveValue(samples: readonly Sample[], at: number): number {
  if (!samples.length || at < samples[0].at) return FLOOR;
  for (let i = samples.length - 1; i >= 0; i--) {
    const a = samples[i];
    if (a.at > at) continue;
    const b = samples[i + 1];
    if (!b) return a.v;
    const x = (at - a.at) / (b.at - a.at);
    const s = x * x * (3 - 2 * x);
    return a.v + (b.v - a.v) * s;
  }
  return FLOOR;
}

export function LevelWave({ label, db, tick, present, live, tone = "mic" }: { label: string; db: number | null; tick: number; present: boolean; live: boolean; tone?: "mic" | "system" }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const samples = useRef<Sample[]>([]);
  const clock = useRef(0);
  const liveRef = useRef(live);
  liveRef.current = live;

  useEffect(() => {
    if (!present) return;
    const s = samples.current;
    s.push({ at: clock.current, v: levelHeight(db) });
    while (s.length > 2 && s[1].at < clock.current - KEEP_SEC) s.shift();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tick]);

  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext("2d");
    if (!el || !ctx) return;
    let raf = 0;
    let last = performance.now();
    let color = "";
    let frame = 0;
    const draw = (now: number) => {
      raf = requestAnimationFrame(draw);
      if (liveRef.current) clock.current += Math.min(0.1, (now - last) / 1000);
      last = now;
      const dpr = window.devicePixelRatio || 1;
      const w = el.clientWidth;
      const h = el.clientHeight;
      if (el.width !== Math.round(w * dpr) || el.height !== Math.round(h * dpr)) {
        el.width = Math.round(w * dpr);
        el.height = Math.round(h * dpr);
      }
      if (frame++ % 30 === 0) color = getComputedStyle(el).color;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
      ctx.fillStyle = color;
      const shown = clock.current - DELAY;
      const speed = BARS_PER_SEC * PITCH;
      const newest = Math.floor(shown * BARS_PER_SEC);
      for (let k = newest; ; k--) {
        const at = k / BARS_PER_SEC;
        const x = w - (shown - at) * speed - BAR;
        if (x < -BAR) break;
        const bh = Math.max(BAR, waveValue(samples.current, at) * barJitter(k) * h);
        ctx.beginPath();
        ctx.roundRect(x, (h - bh) / 2, BAR, bh, BAR / 2);
        ctx.fill();
      }
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, []);

  const now = present ? (db === null ? "—" : `${Math.round(db)} dB`) : t("꺼짐");
  return (
    <div className={cn("flex flex-col gap-1", !present && "opacity-50")}>
      <span className="text-xs text-muted-foreground">
        {label}
        {!present && <span className="ml-1.5 text-subtle-foreground">{t("꺼짐")}</span>}
      </span>
      <div role="meter" aria-label={label} aria-valuemin={-60} aria-valuemax={0} aria-valuenow={db ?? -60} title={now}>
        <canvas
          ref={canvas}
          className={cn("block h-10 w-full [mask-image:linear-gradient(to_right,transparent,black_35%)]", tone === "mic" ? "text-foreground/80" : "text-muted-foreground/60")}
          aria-hidden
        />
      </div>
    </div>
  );
}
