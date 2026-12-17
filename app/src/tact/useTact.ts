import { useCallback, useEffect, useRef, useState } from "react";
import type { AskPhase } from "../ask";
import type { RailTab } from "../rail";
import { requestToRun, type TactAction, type TactRequest } from "./actions";

const TAB: Record<TactRequest["action"], RailTab> = { ask: "ask", summary: "summary", minutes: "minutes", enhance: "memo" };

export function useTactShortcuts(openTab: (k: RailTab) => void, startPolish: () => void) {
  const [tactReq, setTactReq] = useState<TactRequest | null>(null);
  const [askPhase, setAskPhase] = useState<AskPhase | null>(null);
  const seq = useRef(0);
  const doneTact = useCallback((nonce: number) => setTactReq((r) => (r?.nonce === nonce ? null : r)), []);
  const runTact = (action: TactAction, question?: string) => {
    if (action === "polish") return startPolish();
    openTab(TAB[action]);
    setTactReq({ action, nonce: ++seq.current, question });
  };
  return { tactReq, doneTact, runTact, askPhase, setAskPhase };
}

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
