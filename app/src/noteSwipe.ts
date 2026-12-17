import { useSyncExternalStore } from "react";

export const SWIPE_PX = 40;
export const SWIPE_GAP_MS = 250;
export const SWIPE_ATTR = "data-swipe-delete";

export interface SwipeAcc {
  acc: number;
  at: number;
}

export function swipeStep(s: SwipeAcc, dx: number, dy: number, now: number): { s: SwipeAcc; act: "open" | "close" | null } {
  if (Math.abs(dx) <= Math.abs(dy)) return { s: { acc: 0, at: now }, act: null };
  const acc = (now - s.at > SWIPE_GAP_MS ? 0 : s.acc) + dx;
  if (acc >= SWIPE_PX) return { s: { acc: 0, at: now }, act: "open" };
  if (acc <= -SWIPE_PX) return { s: { acc: 0, at: now }, act: "close" };
  return { s: { acc, at: now }, act: null };
}

let open: string | null = null;
const listeners = new Set<() => void>();

const onPointer = (e: PointerEvent) => {
  if (!(e.target as Element | null)?.closest?.(`[${SWIPE_ATTR}]`)) setSwiped(null);
};
const onKey = (e: KeyboardEvent) => {
  if (e.key === "Escape") setSwiped(null);
};
let sideAt = -Infinity;
const onScroll = (e: Event) => {
  const b = document.querySelector(`[${SWIPE_ATTR}]`);
  if (b && !(e.target as Node | null)?.contains?.(b)) return;
  if (performance.now() - sideAt > SWIPE_GAP_MS) setSwiped(null);
};

export function setSwiped(id: string | null): void {
  if (id === open) return;
  const was = open;
  open = id;
  if (was === null) {
    document.addEventListener("pointerdown", onPointer, true);
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("scroll", onScroll, true);
  } else if (id === null) {
    document.removeEventListener("pointerdown", onPointer, true);
    document.removeEventListener("keydown", onKey, true);
    document.removeEventListener("scroll", onScroll, true);
  }
  listeners.forEach((f) => f());
}

let cur: SwipeAcc & { id: string } = { id: "", acc: 0, at: 0 };
export function swipeWheel(id: string, dx: number, dy: number, now = performance.now()): void {
  const r = swipeStep(cur.id === id ? cur : { acc: 0, at: 0 }, dx, dy, now);
  cur = { id, ...r.s };
  if (Math.abs(dx) > Math.abs(dy)) sideAt = now;
  if (r.act === "open") setSwiped(id);
  else if (r.act === "close" && open === id) setSwiped(null);
}

export const swipedId = (): string | null => open;

export const useSwiped = (id: string): boolean =>
  useSyncExternalStore(
    (f) => {
      listeners.add(f);
      return () => void listeners.delete(f);
    },
    () => open === id,
    () => false,
  );
