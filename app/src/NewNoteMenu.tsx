import { useEffect, useRef, useState } from "react";
import { SquarePen } from "lucide-react";
import { buttonVariants } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { MENU, MENU_ITEM } from "@/components/menu";
import { t } from "./i18n";
import { menuKey, NEW_NOTE_ITEMS, openKey, type NewNoteAction } from "./menu";
import { forOs } from "./platform";

export function NewNoteMenu({ onPick, disabled, tips }: { onPick: (a: NewNoteAction) => void; disabled: Partial<Record<NewNoteAction, string>>; tips?: Partial<Record<NewNoteAction, string>> }) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const items = useRef<(HTMLButtonElement | null)[]>([]);
  const focusAt = useRef(0);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) button.current?.focus();
  };
  useEffect(() => {
    if (open) items.current[focusAt.current]?.focus();
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => !wrap.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);

  return (
    <div className="relative" ref={wrap}>
      <button
        ref={button}
        type="button"
        className={buttonVariants({ variant: "outline", size: "icon" }) + " bg-background"}
        aria-label={t("새 노트")}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? "new-note-menu" : undefined}
        aria-keyshortcuts={forOs("Meta+N")}
        title={t("새 노트: 글쓰기, 녹음, 파일 가져오기 (⌘N은 바로 글쓰기)")}
        onClick={() => {
          focusAt.current = 0;
          setOpen((o) => !o);
        }}
        onKeyDown={(e) => {
          const at = e.nativeEvent.isComposing ? null : openKey(e.code, NEW_NOTE_ITEMS.length);
          if (at === null) return;
          e.preventDefault();
          focusAt.current = at;
          setOpen(true);
        }}
      >
        <SquarePen aria-hidden />
      </button>
      {open && (
        <div
          id="new-note-menu"
          className={`${MENU} absolute top-full right-0 z-30 mt-1 w-56`}
          role="menu"
          aria-label={t("새 노트 만들기")}
          onKeyDown={(e) => {
            const move = menuKey(e.code, NEW_NOTE_ITEMS.length, items.current.findIndex((el) => el === document.activeElement));
            if (!move) return;
            if (move.type === "focus") {
              e.preventDefault();
              items.current[move.index]?.focus();
            } else {
              if (e.code === "Escape") e.preventDefault();
              close(true);
            }
          }}
        >
          {NEW_NOTE_ITEMS.map((it, i) => {
            const why = disabled[it.action];
            return (
              <button
                key={it.action}
                ref={(el) => void (items.current[i] = el)}
                type="button"
                role="menuitem"
                tabIndex={-1}
                aria-disabled={why ? true : undefined}
                title={why ?? tips?.[it.action]}
                className={MENU_ITEM}
                onClick={() => {
                  if (why) return;
                  close(true);
                  onPick(it.action);
                }}
              >
                <span>{it.label}</span>
                {it.hint && <Kbd className="ml-auto">{it.hint}</Kbd>}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
