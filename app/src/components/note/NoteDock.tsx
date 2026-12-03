// 노트 화면 아래의 도구 막대 (MeetingView에서 옮김): 손잡이 · 택트 단추(메뉴) · 오른쪽 패널 탭 · 찾아 바꾸기 (docs/design/tact.md 3.2).
// 탭 상태는 useRail이 들고 있고 여기서는 그리기만 한다. 택트 패널은 탭 대신 메뉴의 `대화 보기`로 간다.
// 손잡이로 끌면 네 자리(아래 가운데·왼쪽·오른쪽, 오른쪽 세로) 중 가까운 곳에 붙는다. 누르거나 Enter·우클릭은 자리 메뉴를 연다.
import { useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { createPortal } from "react-dom";
import { GripHorizontal, GripVertical, TextSearch } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dock, DockGroup } from "@/components/ui/dock";
import { Tact } from "@/components/ui/tact";
import { cn } from "@/components/ui/utils";
import { t } from "../../i18n";
import type { Rail } from "../../note/useRail";
import { RAIL_LABEL, railKey } from "../../rail";
import { forOs } from "../../platform";
import { ItemMenu, Popover } from "../../Popover";
import { tactName, type TactAction, type TactMenuAction } from "../../tact/actions";
import { nearestDockPos, type DockPos } from "../../tact/prefs";
import type { BotState } from "../../tact/types";
import { TactBubble } from "./TactBubble";
import { TactMenu } from "./TactMenu";

const POS_LABEL: [DockPos, string][] = [
  ["center", t("아래 가운데")],
  ["left", t("아래 왼쪽")],
  ["right", t("아래 오른쪽")],
  ["side", t("오른쪽 세로")],
];
const ALIGN = { center: "center", left: "start", right: "end", side: "center" } as const;

type Box = { left: number; top: number; width: number; height: number };

/** 끄는 동안 놓을 자리의 점선 윤곽 (화면 기준). 크기는 지금 도크이고 가로↔세로가 바뀌면 너비·높이를 바꿔 어림한다 */
function ghostBox(target: DockPos, area: Box, dock: Box, vertical: boolean): Box {
  const toSide = target === "side";
  const [w, h] = toSide === vertical ? [dock.width, dock.height] : [dock.height, dock.width];
  if (toSide) return { left: area.left + area.width - 12 - w, top: area.top + (area.height - h) / 2, width: w, height: h };
  const top = vertical ? area.top + area.height - 8 - h : dock.top;
  const left = target === "left" ? area.left + 16 : target === "right" ? area.left + area.width - 16 - w : area.left + (area.width - w) / 2;
  return { left, top, width: w, height: h };
}

export function NoteDock({
  rail,
  memoNote,
  recorded,
  busy,
  progress,
  actions,
  onAction,
  onFind,
  pos,
  shown,
  onMove,
  bubble,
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
  /** 고른 자리 (메뉴에 표시) */
  pos: DockPos;
  /** 지금 그리는 자리: 좁은 창에서 세로는 아래 가운데다 (tact/prefs.effectiveDockPos) */
  shown: DockPos;
  onMove: (p: DockPos) => void;
  /** 택트가 먼저 거는 말 (MeetingView가 고른다, tact/offer) */
  bubble?: { text: string; action?: string; onAction?: () => void; onClose: () => void } | null;
}) {
  const btn = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const { tabNow, memoSeen, minutesSeen, railCollapsed, showTab, pickTab, openTab } = rail;
  const tabs = rail.tabs.filter((k) => k !== "ask");
  const focusTab = tabNow === "ask" ? tabs[0] : tabNow; // 택트 패널이 열려 있어도 탭 목록에 키보드로 들어올 수 있게
  const vertical = shown === "side";
  const grip = useRef<HTMLButtonElement>(null);
  const [posMenu, setPosMenu] = useState(false);
  const drag = useRef<{ x: number; y: number; moved: boolean; target: DockPos; area: Box; dock: Box; el: HTMLElement } | null>(null);
  const dragged = useRef(false); // 끌기 뒤에 오는 click은 메뉴를 열지 않는다
  const [ghost, setGhost] = useState<{ box: Box; side: boolean } | null>(null);
  const endDrag = () => {
    if (drag.current) drag.current.el.style.transform = "";
    drag.current = null;
    setGhost(null);
  };
  const onGripDown = (e: ReactPointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0) return;
    const el = e.currentTarget.closest<HTMLElement>("[role=toolbar]");
    const col = e.currentTarget.closest(".meeting")?.querySelector(".transcript-col");
    if (!el || !col) return;
    const r = col.getBoundingClientRect();
    // 좁은 창에서는 본문이 길게 늘어나므로 보이는 부분만 잰다
    const top = Math.max(r.top, 0);
    const area = { left: r.left, top, width: r.width, height: Math.min(r.bottom, window.innerHeight) - top };
    const d = el.getBoundingClientRect();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragged.current = false;
    drag.current = { x: e.clientX, y: e.clientY, moved: false, target: shown, area, dock: { left: d.left, top: d.top, width: d.width, height: d.height }, el };
  };
  const onGripMove = (e: ReactPointerEvent<HTMLButtonElement>) => {
    const g = drag.current;
    if (!g) return;
    const dx = e.clientX - g.x;
    const dy = e.clientY - g.y;
    if (!g.moved && Math.hypot(dx, dy) < 4) return;
    g.moved = true;
    g.el.style.transform = `translate(${dx}px, ${dy}px)`;
    g.target = nearestDockPos(e.clientX, e.clientY, g.area);
    setGhost({ box: ghostBox(g.target, g.area, g.dock, vertical), side: g.target === "side" });
  };
  const onGripUp = () => {
    const g = drag.current;
    endDrag();
    if (!g?.moved) return;
    dragged.current = true;
    if (g.target !== pos) onMove(g.target);
  };
  // 택트는 알약 앞 끝에 걸쳐 솟은 원 안에 산다(목업 "가운데에 떠오른 봇", 2026-12-03 소유자 요청: Dock 높이에 맞춰 작게 그리면 자글자글하다)
  const tactBtn = (
    <button
      ref={btn}
      type="button"
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-label={tactName(busy.text)}
      onClick={() => {
        bubble?.onClose();
        setOpen((o) => !o);
      }}
      className="group grid size-15 place-items-center rounded-full border border-border bg-card p-0.5 shadow-pop outline-none transition-transform hover:scale-105 focus-visible:ring-2 focus-visible:ring-ring active:scale-95"
      // 진행 고리: 교정 진행률만큼 원 둘레를 칠한다
      style={progress !== null ? { background: `conic-gradient(var(--primary) ${progress * 360}deg, var(--card) 0)` } : undefined}
    >
      {/* 택트 SVG는 매 프레임 다시 그려져 누른 요소가 떼기 전에 사라진다: WebKit(앱 창)은 그러면 click을 보내지 않으므로 그림은 포인터를 받지 않는다 */}
      <span className="pointer-events-none grid size-full place-items-center rounded-full bg-card group-aria-expanded:bg-accent">
        <Tact state={busy.state} size={56} animate />
      </span>
    </button>
  );
  return (
    <Dock size="md" label={t("도구 막대")} align={ALIGN[shown]} vertical={vertical} lead={tactBtn}>
      <DockGroup>
        <button
          ref={grip}
          type="button"
          aria-label={t("도구 막대 옮기기")}
          title={t("도구 막대 옮기기")}
          aria-haspopup="menu"
          aria-expanded={posMenu}
          onPointerDown={onGripDown}
          onPointerMove={onGripMove}
          onPointerUp={onGripUp}
          onPointerCancel={endDrag}
          onClick={() => {
            if (dragged.current) dragged.current = false;
            else setPosMenu((o) => !o);
          }}
          onContextMenu={(e) => {
            e.preventDefault();
            setPosMenu(true);
          }}
          className={cn("grid shrink-0 cursor-grab touch-none place-items-center rounded-full text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring active:cursor-grabbing [&_svg]:size-4", vertical ? "h-5 w-10" : "h-10 w-5")}
        >
          {vertical ? <GripHorizontal aria-hidden /> : <GripVertical aria-hidden />}
        </button>
        {posMenu && grip.current && (
          <Popover anchor={grip.current} label={t("도구 막대 자리")} align="start" side={vertical ? "left" : "below"} onClose={() => setPosMenu(false)}>
            {(close) => <ItemMenu close={close} entries={POS_LABEL.map(([p, label]) => ({ id: p, label, checked: p === pos, onSelect: () => p !== pos && onMove(p) }))} />}
          </Popover>
        )}
        {ghost &&
          createPortal(
            <div aria-hidden className={cn("pointer-events-none fixed z-50 border-2 border-dashed border-tact/45", ghost.side ? "rounded-[26px]" : "rounded-full")} style={{ left: ghost.box.left, top: ghost.box.top, width: ghost.box.width, height: ghost.box.height }} />,
            document.body,
          )}
        {/* 일하는 동안 진행 글자(이름과 진행은 택트 단추의 aria-label에 있다). 세로에서는 단추 둘레 고리만 */}
        {!vertical && busy.text && (
          <span aria-hidden className="whitespace-nowrap px-1.5 text-[14px] font-medium tabular-nums">
            {busy.text}
          </span>
        )}
        {bubble && !open && btn.current && <TactBubble anchor={btn.current} side={vertical ? "left" : "top"} {...bubble} />}
        {open && btn.current && <TactMenu anchor={btn.current} side={vertical ? "left" : "below"} actions={actions} onAction={onAction} onOpenChat={() => openTab("ask")} onClose={() => setOpen(false)} />}
      </DockGroup>
      <DockGroup>
        <div
          role="tablist"
          aria-label={t("오른쪽 패널")}
          aria-orientation={vertical ? "vertical" : undefined}
          className={cn("flex items-center gap-0.5", vertical && "flex-col")}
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
              className={cn("shrink-0 whitespace-nowrap rounded-full text-[14px] font-medium text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring aria-selected:bg-accent aria-selected:text-foreground", vertical ? "w-[34px] px-0 py-3 [text-orientation:upright] [writing-mode:vertical-rl]" : "h-[34px] px-3.5", railCollapsed && "aria-selected:bg-transparent aria-selected:text-muted-foreground aria-selected:hover:bg-accent")}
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
