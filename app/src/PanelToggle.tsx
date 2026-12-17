import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { PanelLeft, PanelRight } from "lucide-react";
import { isImeKey } from "./lib";
import { flushMemos } from "./memo";
import { canCollapse, choose, clampWidth, DEFAULT_WIDTHS, EXPANDED, initialPanels, PANEL_TEXT, PANEL_WIDTH, panelKey, readPanels, restore, restoreWidths, revealFor, toggleLabel, widthByKey, WIDTH_LABEL, WIDTHS_KEY, writePanels, type PanelChoice, type PanelIntent, type PanelState, type PanelWidths, type Side } from "./panels";

export interface PanelsApi {
  state: PanelState;
  toggle: (side: Side) => Promise<void>;
  reveal: (intent: PanelIntent) => void;
  registerRight: () => () => void;
  widths: PanelWidths;
  setWidth: (side: Side, px: number, save?: boolean) => void;
}

const NOOP_API: PanelsApi = { state: EXPANDED, toggle: async () => {}, reveal() {}, registerRight: () => () => {}, widths: DEFAULT_WIDTHS, setWidth() {} };

const readWidths = (): PanelWidths => {
  try {
    return restoreWidths(localStorage.getItem(WIDTHS_KEY));
  } catch {
    return DEFAULT_WIDTHS;
  }
};
export const PanelsContext = createContext<PanelsApi>(NOOP_API);
export const usePanels = (): PanelsApi => useContext(PanelsContext);

function moveFocusOut(side: Side): void {
  const t = PANEL_TEXT[side];
  const body = document.getElementById(t.controls);
  if (body?.contains(document.activeElement)) document.getElementById(t.toggleId)?.focus();
}

export function PanelsProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<PanelState>(() => initialPanels(readPanels(), window.innerWidth));
  const ref = useRef(state);
  const rightCount = useRef(0);
  const chosen = useRef<PanelChoice>(restore(readPanels()) ?? {});
  const apply = useCallback((next: PanelState) => {
    ref.current = next;
    setState(next);
  }, []);

  const toggle = useCallback(
    async (side: Side) => {
      const collapse = !ref.current[side];
      if (collapse && !(await canCollapse(side, flushMemos))) return;
      if (ref.current[side] === collapse) return;
      if (collapse) moveFocusOut(side);
      chosen.current = choose(chosen.current, side, collapse);
      writePanels(chosen.current);
      apply({ ...ref.current, [side]: collapse });
    },
    [apply],
  );
  const reveal = useCallback(
    (intent: PanelIntent) => {
      const next = revealFor(ref.current, intent);
      if (next !== ref.current) apply(next);
    },
    [apply],
  );
  const registerRight = useCallback(() => {
    rightCount.current += 1;
    return () => void (rightCount.current -= 1);
  }, []);

  const [widths, setWidths] = useState<PanelWidths>(readWidths);
  const widthsRef = useRef(widths);
  const setWidth = useCallback((side: Side, px: number, save = false) => {
    const cur = widthsRef.current;
    const next = { ...cur, [side]: clampWidth(side, px, cur[side === "left" ? "right" : "left"], window.innerWidth) };
    widthsRef.current = next;
    setWidths(next);
    if (save) {
      try {
        localStorage.setItem(WIDTHS_KEY, JSON.stringify(next));
      } catch {
      }
    }
  }, []);
  useEffect(() => {
    const paint = () => {
      const w = window.innerWidth;
      const left = clampWidth("left", widths.left, PANEL_WIDTH.right.min, w);
      const root = document.documentElement.style;
      root.setProperty("--sidebar-w", `${left}px`);
      root.setProperty("--rail", `${clampWidth("right", widths.right, left, w)}px`);
    };
    paint();
    window.addEventListener("resize", paint);
    return () => window.removeEventListener("resize", paint);
  }, [widths]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const side = panelKey(e);
      if (!side || isImeKey(e) || (side === "right" && rightCount.current === 0)) return;
      e.preventDefault();
      if (!e.repeat) void toggle(side);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [toggle]);

  const api = useMemo<PanelsApi>(() => ({ state, toggle, reveal, registerRight, widths, setWidth }), [state, toggle, reveal, registerRight, widths, setWidth]);
  return <PanelsContext.Provider value={api}>{children}</PanelsContext.Provider>;
}

export function PanelToggle({ side }: { side: Side }) {
  const { state, toggle } = usePanels();
  const collapsed = state[side];
  const t = PANEL_TEXT[side];
  const { label, title } = toggleLabel(side, collapsed);
  return (
    <button type="button" id={t.toggleId} className={`panel-toggle is-${side} absolute z-30 grid size-7 place-items-center rounded-md text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring [&_svg]:size-4 ${side === "left" ? (collapsed ? "top-[48px] left-1/2 -translate-x-1/2" : "top-[14px] right-2") : collapsed ? "top-[12px] left-1/2 -translate-x-1/2" : "top-[12px] right-3"}`} aria-label={label} title={title} aria-expanded={!collapsed} aria-controls={t.controls} aria-keyshortcuts={t.shortcut} onClick={() => void toggle(side)}>
      {side === "left" ? <PanelLeft aria-hidden /> : <PanelRight aria-hidden />}
    </button>
  );
}

export function PanelResizer({ side, className }: { side: Side; className?: string }) {
  const { widths, setWidth } = usePanels();
  const px = widths[side];
  const fromPointer = (x: number) => (side === "left" ? x : window.innerWidth - x);
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={WIDTH_LABEL[side]}
      title={WIDTH_LABEL[side]}
      aria-valuenow={px}
      aria-valuemin={PANEL_WIDTH[side].min}
      aria-valuemax={PANEL_WIDTH[side].max}
      tabIndex={0}
      className={`group absolute inset-y-0 z-20 w-2 cursor-col-resize outline-none ${side === "left" ? "-right-1" : "-left-1"} ${className ?? ""}`}
      onPointerDown={(e) => {
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) setWidth(side, fromPointer(e.clientX));
      }}
      onPointerUp={(e) => {
        if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
        e.currentTarget.releasePointerCapture(e.pointerId);
        setWidth(side, fromPointer(e.clientX), true);
      }}
      onDoubleClick={() => setWidth(side, PANEL_WIDTH[side].def, true)}
      onKeyDown={(e) => {
        const next = widthByKey(side, e.key, px);
        if (next === null) return;
        e.preventDefault();
        setWidth(side, next, true);
      }}
    >
      <span aria-hidden className="absolute inset-y-0 left-1/2 w-px -translate-x-1/2 bg-transparent transition-colors group-hover:bg-ring/60 group-focus-visible:bg-ring group-active:bg-ring" />
    </div>
  );
}

