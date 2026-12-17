import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Check } from "lucide-react";
import { Kbd } from "@/components/ui/kbd";
import { MENU, MENU_ITEM } from "@/components/menu";
import { cn } from "@/components/ui/utils";
import { menuKey } from "./menu";

export type Close = (refocus?: boolean) => void;

export function Popover({
  anchor,
  label,
  role = "menu",
  align = "end",
  side = "below",
  onClose,
  children,
}: {
  anchor: HTMLElement;
  label: string;
  role?: "menu" | "group" | "dialog";
  align?: "start" | "end";
  side?: "below" | "left";
  onClose: () => void;
  children: (close: Close) => ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const close: Close = (refocus = false) => {
    onClose();
    if (refocus) anchor.focus();
  };
  const closeRef = useRef(close);
  closeRef.current = close;

  useLayoutEffect(() => {
    const r = anchor.getBoundingClientRect();
    const w = box.current?.offsetWidth ?? 220;
    const h = box.current?.offsetHeight ?? 0;
    let left: number, top: number;
    if (side === "left") {
      left = Math.max(8, r.left - 4 - w);
      top = Math.max(8, Math.min(window.innerHeight - h - 8, r.top));
    } else {
      left = Math.max(8, Math.min(window.innerWidth - w - 8, align === "start" ? r.left : r.right - w));
      const below = r.bottom + 4;
      top = below + h > window.innerHeight - 8 ? Math.max(8, r.top - 4 - h) : below;
    }
    setPos((p) => (p && p.left === left && p.top === top ? p : { left, top }));
  });

  useEffect(() => {
    const down = (e: PointerEvent) => {
      const t = e.target as Node;
      if (!box.current?.contains(t) && !anchor.contains(t)) closeRef.current();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.isComposing) {
        e.preventDefault();
        e.stopPropagation();
        closeRef.current(true);
      } else if (e.key === "Tab" && role === "dialog") {
        const f = box.current?.querySelectorAll<HTMLElement>("button:not(:disabled), textarea:not(:disabled), input:not(:disabled), a[href]") ?? [];
        const edge = e.shiftKey ? f[0] : f[f.length - 1];
        if (!edge || document.activeElement === edge || !box.current?.contains(document.activeElement)) closeRef.current(true);
      }
    };
    const away = (e: Event) => {
      if (!box.current?.contains(e.target as Node)) closeRef.current();
    };
    document.addEventListener("pointerdown", down, true);
    document.addEventListener("keydown", key, true);
    document.addEventListener("scroll", away, true);
    window.addEventListener("resize", away);
    return () => {
      document.removeEventListener("pointerdown", down, true);
      document.removeEventListener("keydown", key, true);
      document.removeEventListener("scroll", away, true);
      window.removeEventListener("resize", away);
    };
  }, [anchor, role]);

  return createPortal(
    <div ref={box} className={cn(MENU, "fixed z-50 min-w-[200px] max-w-[320px]")} role={role} aria-label={label} style={{ left: pos?.left ?? -9999, top: pos?.top ?? -9999 }}>
      {children(close)}
    </div>,
    document.body,
  );
}

export interface MenuEntry {
  id: string;
  label: string;
  onSelect: () => void;
  checked?: boolean;
  indent?: number;
  disabled?: string;
  title?: string;
  danger?: boolean;
  hint?: string;
  divider?: boolean;
  stay?: boolean;
}

export function ItemMenu({ entries, close }: { entries: MenuEntry[]; close: Close }) {
  const items = useRef<(HTMLButtonElement | null)[]>([]);
  useEffect(() => {
    const first = Math.max(0, entries.findIndex((e) => e.checked));
    items.current[first]?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return (
    <div
      className="flex max-h-[min(420px,70vh)] flex-col overflow-y-auto"
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        const move = menuKey(e.code, entries.length, items.current.findIndex((el) => el === document.activeElement));
        if (!move) return;
        if (move.type === "focus") {
          e.preventDefault();
          items.current[move.index]?.focus();
        } else if (e.code === "Tab") close(true);
      }}
    >
      {entries.map((it, i) => (
        <Fragment key={it.id}>
        {it.divider && <hr className="my-1 border-border" />}
        <button
          ref={(el) => void (items.current[i] = el)}
          type="button"
          role={it.checked === undefined ? "menuitem" : "menuitemradio"}
          aria-checked={it.checked}
          aria-disabled={it.disabled ? true : undefined}
          title={it.disabled ?? it.title}
          tabIndex={-1}
          className={cn(MENU_ITEM, it.danger && "text-destructive")}
          style={it.indent ? { paddingLeft: 8 + it.indent * 14 } : undefined}
          onClick={() => {
            if (it.disabled) return;
            it.onSelect();
            if (!it.stay) close(true);
          }}
        >
          {it.checked !== undefined && <span className="grid w-4 shrink-0 place-items-center" aria-hidden>{it.checked && <Check />}</span>}
          <span className="min-w-0 flex-1 truncate">{it.label}</span>
          {it.hint && <Kbd>{it.hint}</Kbd>}
        </button>
        </Fragment>
      ))}
    </div>
  );
}
