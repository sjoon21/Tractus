// 노트 화면 아래의 도구 막대 (MeetingView에서 옮김): 택트 단추(메뉴) · 오른쪽 패널 탭 · 찾아 바꾸기 (docs/design/tact.md 3.2).
// 탭 상태는 useRail이 들고 있고 여기서는 그리기만 한다. 택트 패널은 탭 대신 메뉴의 `대화 보기`로 간다.
import { useRef, useState } from "react";
import { TextSearch } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dock, DockGroup } from "@/components/ui/dock";
import { Tact } from "@/components/ui/tact";
import { cn } from "@/components/ui/utils";
import { t } from "../../i18n";
import type { Rail } from "../../note/useRail";
import { RAIL_LABEL, railKey } from "../../rail";
import { forOs } from "../../platform";
import type { TactAction, TactMenuAction } from "../../tact/actions";
import type { BotState } from "../../tact/types";
import { TactMenu } from "./TactMenu";

export function NoteDock({
  rail,
  memoNote,
  recorded,
  busy,
  progress,
  actions,
  onAction,
  onFind,
}: {
  rail: Rail;
  memoNote: boolean;
  /** 변환 전 노트: 대화가 없어 찾기를 보이지 않는다 */
  recorded: boolean;
  /** 택트 단추의 얼굴과 글 (tact/actions.tactBusy) */
  busy: { state: BotState; text: string | null };
  /** 교정이 맨 앞 작업일 때의 진행률 0..1 (없으면 막대 없음) */
  progress: number | null;
  actions: TactMenuAction[];
  onAction: (a: TactAction, question?: string) => void;
  onFind: () => void;
}) {
  const btn = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const { tabNow, memoSeen, minutesSeen, railCollapsed, showTab, pickTab, openTab } = rail;
  const tabs = rail.tabs.filter((k) => k !== "ask");
  const focusTab = tabNow === "ask" ? tabs[0] : tabNow; // 택트 패널이 열려 있어도 탭 목록에 키보드로 들어올 수 있게
  return (
    <Dock size="md" label={t("도구 막대")}>
      <DockGroup>
        <button
          ref={btn}
          type="button"
          aria-haspopup="menu"
          aria-expanded={open}
          aria-label={t("택트")}
          onClick={() => setOpen((o) => !o)}
          className="relative flex h-10 shrink-0 items-center gap-1.5 rounded-full pr-3.5 pl-[3px] text-[14px] font-medium tabular-nums outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring aria-expanded:bg-accent"
        >
          <Tact state={busy.state} size={36} animate={busy.state !== "idle"} />
          <span className="whitespace-nowrap">{busy.text ?? t("택트")}</span>
          {progress !== null && <span aria-hidden className="absolute right-3.5 bottom-1 left-[42px] h-0.5 origin-left rounded-full bg-primary transition-transform" style={{ transform: `scaleX(${progress})` }} />}
        </button>
        {open && btn.current && <TactMenu anchor={btn.current} actions={actions} onAction={onAction} onOpenChat={() => openTab("ask")} onClose={() => setOpen(false)} />}
      </DockGroup>
      <DockGroup>
        <div
          role="tablist"
          aria-label={t("오른쪽 패널")}
          className="flex items-center gap-0.5"
          onKeyDown={(e) => {
            if (e.metaKey || e.ctrlKey || e.altKey) return; // Shift+←→도 탭을 옮긴다: 막지 않으면 재생 단축키가 큰 폭으로 되감는다
            const next = railKey(tabs, tabNow, e.code);
            if (!next) return;
            // 재생 단축키(←→ 5초 이동)가 이 키를 다시 쓰지 않게 막는다: 전역 단축키는 defaultPrevented면 지나간다
            e.preventDefault();
            showTab(next);
            document.getElementById(`tab-${next}`)?.focus();
          }}
        >
          {tabs.map((k) => (
            <button
              key={k}
              id={`tab-${k}`}
              role="tab"
              aria-selected={tabNow === k}
              aria-controls={k === "summary" || (k === "minutes" ? minutesSeen : memoSeen) ? `panel-${k}` : undefined}
              tabIndex={focusTab === k ? 0 : -1}
              onClick={() => pickTab(k)}
              className={cn("h-[34px] shrink-0 whitespace-nowrap rounded-full px-3.5 text-[14px] font-medium text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring aria-selected:bg-accent aria-selected:text-foreground", railCollapsed && "aria-selected:bg-transparent aria-selected:text-muted-foreground aria-selected:hover:bg-accent")}
            >
              {RAIL_LABEL[k]}
            </button>
          ))}
        </div>
      </DockGroup>
      {!memoNote && !recorded && (
        <DockGroup>
          <Button variant="ghost" size="icon-sm" aria-label={t("찾아 바꾸기")} title={t("찾아 바꾸기 (⌘F)")} onClick={onFind} aria-keyshortcuts={forOs("Meta+F")}>
            <TextSearch aria-hidden />
          </Button>
        </DockGroup>
      )}
    </Dock>
  );
}
