// 질문·메모·회의록 탭은 처음 열 때 만들고 그 뒤에는 숨겨도 둔다(스트리밍·쓰던 글이 이어지게): askSeen·memoSeen·minutesSeen.  // words-ok: 회의록은 문서 이름
import { useCallback, useEffect, useState } from "react";
import { flushMemos } from "../memo";
import type { MemoTarget } from "../MemoView";
import { usePanels } from "../PanelToggle";
import { railTabs, tabClickPlan, validTab, type RailTab } from "../rail";

export function useRail(memoNote: boolean, memoRef: { readonly current: boolean }, setMemoPick: (t: MemoTarget) => void) {
  const [tab, setTab] = useState<RailTab>("summary");
  const { state: panels, reveal, registerRight, toggle: toggleRail } = usePanels();
  useEffect(() => registerRight(), [registerRight]);
  const railCollapsed = panels.right;
  const [askSeen, setAskSeen] = useState(false);
  const [memoSeen, setMemoSeen] = useState(false);
  const [minutesSeen, setMinutesSeen] = useState(false);
  const tabs = railTabs(memoNote);
  const tabNow = validTab(tabs, tab);
  const showTab = (k: RailTab, focusMemo = false) => {
    if (tabNow === "memo" && k !== "memo") void flushMemos();
    setTab(k);
    if (k === "ask") setAskSeen(true);
    if (k === "minutes") setMinutesSeen(true);
    if (k === "memo") {
      setMemoSeen(true);
      if (focusMemo) setMemoPick({ segId: null, nonce: Date.now() });
    }
  };
  const pickTab = (k: RailTab) => {
    const plan = tabClickPlan({ narrow: window.matchMedia("(max-width: 1180px)").matches, collapsed: railCollapsed, current: tabNow, clicked: k });
    if (plan.kind === "fold") return void toggleRail("right");
    showTab(k, k === "memo");
    if (plan.expand) void toggleRail("right");
    if (plan.scroll) window.setTimeout(() => document.getElementById("rail-body")?.scrollIntoView({ block: "start", behavior: "smooth" }), 80);
  };
  const openTab = (k: RailTab) => {
    showTab(k);
    if (railCollapsed) void toggleRail("right");
    if (window.matchMedia("(max-width: 1180px)").matches) window.setTimeout(() => document.getElementById("rail-body")?.scrollIntoView({ block: "start", behavior: "smooth" }), 80);
  };
  const openMemoLine = useCallback(
    (segId: string | null) => {
      if (!memoRef.current) {
        setTab("memo");
        setMemoSeen(true);
        reveal({ kind: "memo-line", memoNote: false });
      }
      setMemoPick({ segId, nonce: Date.now() });
    },
    [reveal, memoRef, setMemoPick],
  );
  return { tab, tabs, tabNow, askSeen, memoSeen, minutesSeen, railCollapsed, showTab, pickTab, openTab, openMemoLine };
}

export type Rail = ReturnType<typeof useRail>;
