import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { TactLiquid } from "@/components/ui/tact-liquid";
import type { BotState } from "@/tact/types";

const MOODS: readonly BotState[] = ["idle", "retrieve", "thinking", "writing", "done"];
const SAY_MS = 6000;
const OFF_KEY = "tractus:tact-off";

const moodOf = (el: Element): BotState => {
  const m = el.getAttribute("data-tact-mood") as BotState | null;
  return m && MOODS.includes(m) ? m : "idle";
};

function SideTact({ hideLabel }: { hideLabel: string }) {
  const [mood, setMood] = useState<BotState>("idle");
  const [line, setLine] = useState("");
  const [shown, setShown] = useState(false);
  const [surprise, setSurprise] = useState(0);
  const [nudge, setNudge] = useState(0);
  const [off, setOff] = useState(false);

  useEffect(() => {
    const io = new IntersectionObserver(
      (es) => {
        const hit = es.find((e) => e.isIntersecting);
        if (!hit) return;
        setMood(moodOf(hit.target));
        setLine(hit.target.getAttribute("data-tact-say") ?? "");
        setNudge((n) => n + 1);
      },
      { rootMargin: "-45% 0px -45% 0px" },
    );
    document.querySelectorAll("[data-tact-mood]").forEach((el) => io.observe(el));
    const hello = setTimeout(() => setSurprise(1), 900);
    return () => {
      io.disconnect();
      clearTimeout(hello);
    };
  }, []);

  useEffect(() => {
    if (!nudge || !line) return;
    setShown(true);
    const id = setTimeout(() => setShown(false), SAY_MS);
    return () => clearTimeout(id);
  }, [nudge, line]);

  if (off) return null;
  return (
    <>
      <p className={shown ? "tact-say on" : "tact-say"} role="status" aria-live="polite">
        {line}
      </p>
      <div className="tact-wrap" onClick={() => setNudge((n) => n + 1)}>
        <TactLiquid state={mood} size={160} follow surprise={surprise} className="tact-fig" />
      </div>
      <button
        type="button"
        className="tact-x"
        aria-label={hideLabel}
        title={hideLabel}
        onClick={() => {
          setOff(true);
          try {
            sessionStorage.setItem(OFF_KEY, "1");
          } catch {}
        }}
      >
        ×
      </button>
    </>
  );
}

const host = document.querySelector<HTMLElement>("[data-tact-side]");
let gone = false;
try {
  gone = sessionStorage.getItem(OFF_KEY) === "1";
} catch {}
if (host && !gone) {
  createRoot(host).render(<SideTact hideLabel={host.dataset.hideLabel ?? "Hide Tact"} />);
}
