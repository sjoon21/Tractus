// Quirk: Tauri 창은 macOS에서 끌어 놓기 이벤트를 먼저 가져가 웹 쪽 dragover와 drop이 오지 않을 수 있다.
import { useSyncExternalStore } from "react";

export const DROP_ATTR = "data-folder-drop";
export const DROP_NONE = "none";
const START_PX = 5;

export function parseDrop(attr: string | null): { target: string | null } | null {
  if (attr === null || attr === "") return null;
  return { target: attr === DROP_NONE ? null : attr };
}

type Over = string | null;
let over: Over = null;
const changed = new Set<() => void>();
const setOver = (v: Over) => {
  if (v === over) return;
  over = v;
  changed.forEach((f) => f());
};
export const useDragOver = (): Over =>
  useSyncExternalStore(
    (f) => {
      changed.add(f);
      return () => void changed.delete(f);
    },
    () => over,
    () => null,
  );

type DropHandler = (id: string, target: string | null) => void;
const handlers = new Set<DropHandler>();
export const onNoteDrop = (h: DropHandler): (() => void) => {
  handlers.add(h);
  return () => void handlers.delete(h);
};

const rowAt = (x: number, y: number): string | null => document.elementFromPoint(x, y)?.closest(`[${DROP_ATTR}]`)?.getAttribute(DROP_ATTR) ?? null;

export function startNoteDrag(e: { button: number; pointerType: string; clientX: number; clientY: number }, id: string, title: string): void {
  if (e.button !== 0 || e.pointerType === "touch") return;
  const x0 = e.clientX;
  const y0 = e.clientY;
  let ghost: HTMLElement | null = null;

  const onMove = (m: PointerEvent) => {
    if (!ghost) {
      if (Math.hypot(m.clientX - x0, m.clientY - y0) < START_PX) return;
      ghost = document.createElement("div");
      ghost.className = "note-drag-ghost";
      ghost.textContent = title;
      document.body.append(ghost);
      document.body.classList.add("is-note-dragging");
    }
    ghost.style.transform = `translate(${m.clientX + 12}px, ${m.clientY + 12}px)`;
    setOver(rowAt(m.clientX, m.clientY));
  };
  const finish = (u: PointerEvent | null) => {
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", finish);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", onKey);
    if (!ghost) return;
    ghost.remove();
    document.body.classList.remove("is-note-dragging");
    setOver(null);
    const drop = u ? parseDrop(rowAt(u.clientX, u.clientY)) : null;
    const stop = (c: Event) => c.stopPropagation();
    window.addEventListener("click", stop, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", stop, { capture: true }), 0);
    if (drop) handlers.forEach((h) => h(id, drop.target));
  };
  const cancel = () => finish(null);
  const onKey = (k: KeyboardEvent) => {
    if (k.key === "Escape") finish(null);
  };
  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", finish);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", onKey);
}
