// 택트 메뉴 (docs/design/tact.md 3.2): 인사 · 질문 입력 · 패널 동작 줄 · 대화 보기 · ⌘J 안내. 줄은 패널로 가는 지름길이다(app/DESIGN.md Dock 예외).
// 고르면 닫고 onAction을 부른다. 못 하는 줄은 이유를 title로 말하고 잠근다(gated:). 입력칸이 있어 메뉴가 아니라 대화 상자(role="dialog")다
import { useState } from "react";
import { MENU_ITEM } from "@/components/menu";
import { Tact } from "@/components/ui/tact";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/components/ui/utils";
import { t } from "../../i18n";
import { isImeKey } from "../../lib";
import { Popover } from "../../Popover";
import type { TactAction, TactMenuAction } from "../../tact/actions";

export function TactMenu({ anchor, side, actions, onAction, onOpenChat, onClose }: { anchor: HTMLElement; side: "below" | "left"; actions: TactMenuAction[]; onAction: (a: TactAction, question?: string) => void; onOpenChat: () => void; onClose: () => void }) {
  const [q, setQ] = useState("");
  const send = () => {
    const question = q.trim();
    if (!question) return;
    onClose();
    onAction("ask", question);
  };
  return (
    <Popover anchor={anchor} label={t("택트")} role="dialog" align="start" side={side} onClose={onClose}>
      {(close) => (
        <div className="flex w-[296px] flex-col gap-1">
          <p className="m-0 flex items-center gap-2 px-2 pt-1 text-[13px] font-medium">
            <Tact state="idle" size={24} animate />
            {t("무엇을 도와줄까요?")}
          </p>
          <Textarea
            autoFocus
            rows={2}
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder={t("이 노트에 대해 물어보세요…")}
            aria-label={t("이 노트에 대해 물어보세요…")}
            className="min-h-0 resize-none"
            onKeyDown={(e) => {
              if (e.key !== "Enter" || e.shiftKey || isImeKey(e.nativeEvent)) return;
              e.preventDefault();
              send();
            }}
          />
          {actions.map((a) => (
            <button
              key={a.id}
              type="button"
              aria-disabled={a.blocked ? true : undefined}
              title={a.blocked ?? undefined}
              className={cn(MENU_ITEM, "h-auto flex-col items-start gap-0 py-1.5")}
              onClick={() => {
                if (a.blocked) return;
                close();
                onAction(a.id);
              }}
            >
              <span>{a.label}</span>
              <span className="text-xs text-muted-foreground">{a.hint}</span>
              {a.meta && <span className="max-w-full truncate text-[11px] text-subtle-foreground">{a.meta}</span>}
            </button>
          ))}
          <button
            type="button"
            className={MENU_ITEM}
            onClick={() => {
              close();
              onOpenChat();
            }}
          >
            {t("대화 보기")}
          </button>
          <p className="m-0 border-t border-border px-2 pt-1.5 pb-0.5 text-xs text-muted-foreground">{t("⌘J 전체 노트에 묻기")}</p>
        </div>
      )}
    </Popover>
  );
}
