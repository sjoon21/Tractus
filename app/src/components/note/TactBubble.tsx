import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Button } from "@/components/ui/button";
import { t } from "../../i18n";

const CLOSE_MS = 10_000;
const GAP = 10;
const MARGIN = 12;

export function TactBubble({ anchor, side = "top", text, action, onAction, onClose }: { anchor: HTMLElement; side?: "top" | "left"; text: string; action?: string; onAction?: () => void; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ top: number; left: number } | null>(null);
  const [held, setHeld] = useState({ hover: false, focus: false });
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useLayoutEffect(() => {
    const place = () => {
      const a = anchor.getBoundingClientRect();
      const b = box.current?.getBoundingClientRect();
      if (!b) return;
      const clampX = (x: number) => Math.max(MARGIN, Math.min(x, window.innerWidth - b.width - MARGIN));
      const clampY = (y: number) => Math.max(MARGIN, Math.min(y, window.innerHeight - b.height - MARGIN));
      const p = side === "left" ? { top: clampY(a.top + a.height / 2 - b.height / 2), left: clampX(a.left - GAP - b.width) } : { top: clampY(a.top - GAP - b.height), left: clampX(a.left) };
      setPos((o) => (o && o.top === p.top && o.left === p.left ? o : p));
    };
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [anchor, side, text]);

  useEffect(() => {
    if (held.hover || held.focus) return;
    const timer = window.setTimeout(() => closeRef.current(), CLOSE_MS);
    return () => window.clearTimeout(timer);
  }, [held.hover, held.focus]);

  return createPortal(
    <div
      ref={box}
      role="status"
      className="tact-bubble fixed z-[60] w-[280px] rounded-xl border border-border bg-card px-3.5 py-3 text-card-foreground shadow-pop"
      style={{ top: pos?.top ?? -9999, left: pos?.left ?? -9999, visibility: pos ? "visible" : "hidden" }}
      onPointerEnter={() => setHeld((h) => ({ ...h, hover: true }))}
      onPointerLeave={() => setHeld((h) => ({ ...h, hover: false }))}
      onFocus={() => setHeld((h) => ({ ...h, focus: true }))}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setHeld((h) => ({ ...h, focus: false }))}
    >
      <p className="m-0 text-[13px] leading-5">{text}</p>
      <div className="mt-2.5 flex items-center justify-end gap-2">
        <Button variant="ghost" size="sm" className="h-7" onClick={onClose}>
          {action ? t("괜찮아요") : t("닫기")}
        </Button>
        {action && onAction && (
          <Button size="sm" className="h-7" onClick={onAction}>
            {action}
          </Button>
        )}
      </div>
    </div>,
    document.body,
  );
}
