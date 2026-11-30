// 택트 지름길의 React 쪽: 노트 화면이 요청을 들고(useTactShortcuts), 각 패널이 받아 처리한다(useTactRequest). 규칙은 actions.requestToRun.
import { useCallback, useEffect, useRef, useState } from "react";
import type { AskPhase } from "../ask";
import type { RailTab } from "../rail";
import { requestToRun, type TactAction, type TactRequest } from "./actions";

const TAB: Record<TactRequest["action"], RailTab> = { ask: "ask", summary: "summary", minutes: "minutes", enhance: "memo" };

/** 노트 화면(MeetingView)의 요청 상태. polish는 패널이 없어 바로 시작하고, 나머지는 탭을 열고 요청을 남긴다 */
export function useTactShortcuts(openTab: (k: RailTab) => void, startPolish: () => void) {
  const [tactReq, setTactReq] = useState<TactRequest | null>(null);
  const [askPhase, setAskPhase] = useState<AskPhase | null>(null);
  const seq = useRef(0); // 처리한 요청은 지우므로 nonce는 따로 센다 (패널이 기억한 nonce보다 늘 크게)
  const doneTact = useCallback((nonce: number) => setTactReq((r) => (r?.nonce === nonce ? null : r)), []);
  const runTact = (action: TactAction, question?: string) => {
    if (action === "polish") return startPolish();
    openTab(TAB[action]);
    setTactReq({ action, nonce: ++seq.current, question });
  };
  return { tactReq, doneTact, runTact, askPhase, setAskPhase };
}

/**
 * 패널이 자기 요청을 처리한다: 준비되면 한 번만, 결과가 있으면 열기만 하고(open) 없으면 run을 부른다.
 * 처리한 nonce를 기억해 다시 그려도 두 번 시작하지 않는다
 */
export function useTactRequest(req: TactRequest | null | undefined, done: ((nonce: number) => void) | undefined, action: TactRequest["action"], ready: boolean, hasResult: boolean, run: (req: TactRequest) => void) {
  const handled = useRef(0);
  useEffect(() => {
    if (!req) return;
    const what = requestToRun(req, action, handled.current, ready, hasResult);
    if (what !== "run" && what !== "open") return;
    handled.current = req.nonce;
    done?.(req.nonce);
    if (what === "run") run(req);
  });
}
