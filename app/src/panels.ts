import { t } from "./i18n";
import { forOs, isMod, isOtherMod, OS, type Os } from "./platform";

export type Side = "left" | "right";
export interface PanelState {
  left: boolean;
  right: boolean;
}

export const EXPANDED: PanelState = { left: false, right: false };
export const PANELS_KEY = "tractus.panels.v1";
export const NARROW_PX = 960;

export const PANEL_TEXT = {
  left: { collapse: t("노트 목록 접기"), expand: t("노트 목록 펼치기"), controls: "sidebar-body", toggleId: "panel-toggle-left", key: forOs("⌘B"), shortcut: forOs("Meta+B") },
  right: { collapse: t("오른쪽 패널 접기"), expand: t("오른쪽 패널 펼치기"), controls: "rail-body", toggleId: "panel-toggle-right", key: forOs("⌥⌘B"), shortcut: forOs("Alt+Meta+B") },
} as const;

export const toggleLabel = (side: Side, collapsed: boolean): { label: string; title: string } => {
  const p = PANEL_TEXT[side];
  const label = collapsed ? p.expand : p.collapse;
  return { label, title: `${label} (${p.key})` };
};

export const RAIL_REC_LABEL = { idle: t("녹음"), live: t("녹음 중"), asking: t("녹음 끝남"), converting: t("변환 중…") } as const;
export const railPendingLabel = (n: number): string => t("변환 대기 중인 녹음 {n}개", { n });
export const railRecState = (s: { recording: boolean; busy: boolean; asking?: boolean }): keyof typeof RAIL_REC_LABEL => (s.recording ? "live" : s.asking ? "asking" : s.busy ? "converting" : "idle");

export const togglePanel = (s: PanelState, side: Side): PanelState => ({ ...s, [side]: !s[side] });

export type PanelIntent =
  | { kind: "memo-line"; memoNote: boolean }
  | { kind: "seek" }
  | { kind: "open-note" }
  | { kind: "record" };

export const needsRight = (i: PanelIntent): boolean => i.kind === "memo-line" && !i.memoNote;

export function revealFor(s: PanelState, i: PanelIntent): PanelState {
  return s.right && needsRight(i) ? { ...s, right: false } : s;
}

export type PanelChoice = Partial<PanelState>;

export const serialize = (c: PanelChoice): string => JSON.stringify({ left: c.left, right: c.right });

export const choose = (c: PanelChoice, side: Side, collapsed: boolean): PanelChoice => ({ ...c, [side]: collapsed });

export function restore(raw: string | null | undefined): PanelChoice | null {
  if (!raw) return null;
  try {
    const v: unknown = JSON.parse(raw);
    if (typeof v !== "object" || v === null) return null;
    const { left, right } = v as Record<string, unknown>;
    const c: PanelChoice = { ...(typeof left === "boolean" && { left }), ...(typeof right === "boolean" && { right }) };
    return Object.keys(c).length ? c : null;
  } catch {
    return null;
  }
}

export function initialPanels(raw: string | null | undefined, width: number): PanelState {
  const c = restore(raw);
  return { left: c?.left ?? false, right: c?.right ?? (Number.isFinite(width) && width < NARROW_PX) };
}

type Store = Pick<Storage, "getItem" | "setItem">;
const defaultStore = (): Store | null => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

export function readPanels(store: Store | null = defaultStore()): string | null {
  try {
    return store?.getItem(PANELS_KEY) ?? null;
  } catch {
    return null;
  }
}

export function writePanels(s: PanelChoice, store: Store | null = defaultStore()): void {
  try {
    store?.setItem(PANELS_KEY, serialize(s));
  } catch {
  }
}

export async function canCollapse(side: Side, flush: () => Promise<boolean>): Promise<boolean> {
  return side === "right" ? flush() : true;
}

// Quirk: 한글 입력 상태와 ⌥ 조합에서는 e.key가 다른 글자라 e.code로 본다.
export function panelKey(e: { code: string; metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; altKey: boolean }, os: Os = OS): Side | null {
  if (e.code !== "KeyB" || !isMod(e, os) || isOtherMod(e, os) || e.shiftKey) return null;
  return e.altKey ? "right" : "left";
}

export const PANEL_WIDTH = { left: { min: 200, max: 400, def: 260 }, right: { min: 280, max: 560, def: 340 } } as const;
export const CENTER_MIN_PX = 420;
export const WIDTH_STEP_PX = 16;
export const WIDTHS_KEY = "tractus.panelWidths.v1";
export type PanelWidths = Record<Side, number>;
export const DEFAULT_WIDTHS: PanelWidths = { left: PANEL_WIDTH.left.def, right: PANEL_WIDTH.right.def };

export function clampWidth(side: Side, px: number, other: number, windowW: number): number {
  const { min, max } = PANEL_WIDTH[side];
  const room = Number.isFinite(windowW) ? windowW - other - CENTER_MIN_PX : max;
  return Math.round(Math.max(min, Math.min(px, max, room)));
}

export function restoreWidths(raw: string | null | undefined): PanelWidths {
  try {
    const v = raw ? (JSON.parse(raw) as Record<string, unknown>) : {};
    const pick = (side: Side) => (typeof v[side] === "number" && Number.isFinite(v[side]) ? Math.min(PANEL_WIDTH[side].max, Math.max(PANEL_WIDTH[side].min, v[side] as number)) : PANEL_WIDTH[side].def);
    return { left: pick("left"), right: pick("right") };
  } catch {
    return DEFAULT_WIDTHS;
  }
}

export function widthByKey(side: Side, key: string, px: number): number | null {
  if (key === "Home") return PANEL_WIDTH[side].min;
  if (key === "End") return PANEL_WIDTH[side].max;
  if (key !== "ArrowLeft" && key !== "ArrowRight") return null;
  const grow = (key === "ArrowRight") === (side === "left");
  return px + (grow ? WIDTH_STEP_PX : -WIDTH_STEP_PX);
}

export const WIDTH_LABEL: Record<Side, string> = { left: t("노트 목록 폭 조절"), right: t("오른쪽 패널 폭 조절") };
