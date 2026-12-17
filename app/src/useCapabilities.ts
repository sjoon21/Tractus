import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { api } from "./api";
import { decide, OK, type CapId, type Decision, type DoctorCap, type DoctorReport, type Fix } from "./caps";

export interface CapsValue {
  loading: boolean;
  report: DoctorReport | null;
  caps: DoctorCap[];
  can: (id: CapId) => Decision;
  refresh: () => Promise<void>;
  openModels: () => void;
  openCheckup: () => void;
  fixAction: (fix: Fix) => void;
}

const NOOP = () => {};
const DEFAULT: CapsValue = { loading: false, report: null, caps: [], can: () => OK, refresh: async () => {}, openModels: NOOP, openCheckup: NOOP, fixAction: NOOP };

export const CapsContext = createContext<CapsValue>(DEFAULT);
export const useCapabilities = (): CapsValue => useContext(CapsContext);

export const FOCUS_REFRESH_GAP_MS = 5000;
export const FOCUS_DEBOUNCE_MS = 600;

export const focusRefreshDue = (lastAt: number, now: number, inFlight: boolean, gap = FOCUS_REFRESH_GAP_MS): boolean => !inFlight && now - lastAt >= gap;

export function useCapabilitiesState(actions: { openModels: () => void; openCheckup: () => void; openSettings: () => void }): CapsValue {
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [loading, setLoading] = useState(true);
  const inFlight = useRef<Promise<void> | null>(null);
  const lastAt = useRef(0);

  const refresh = useCallback((): Promise<void> => {
    if (inFlight.current) return inFlight.current;
    const p = api
      .doctor()
      .then(setReport, () => setReport(null))
      .finally(() => {
        lastAt.current = Date.now();
        inFlight.current = null;
        setLoading(false);
      });
    inFlight.current = p;
    return p;
  }, []);

  useEffect(() => void refresh(), [refresh]);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const onFocus = () => {
      clearTimeout(timer);
      timer = setTimeout(() => focusRefreshDue(lastAt.current, Date.now(), inFlight.current !== null) && void refresh(), FOCUS_DEBOUNCE_MS);
    };
    window.addEventListener("focus", onFocus);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("focus", onFocus);
    };
  }, [refresh]);

  const { openModels, openCheckup, openSettings } = actions;
  const fixAction = useCallback(
    (fix: Fix) => (fix.kind === "models" ? openModels() : fix.kind === "checkup" ? openCheckup() : openSettings()),
    [openModels, openCheckup, openSettings],
  );
  const can = useCallback((id: CapId) => decide(report, id), [report]);
  return useMemo(
    () => ({ loading, report, caps: report?.doctor?.capabilities ?? [], can, refresh, openModels, openCheckup, fixAction }),
    [loading, report, can, refresh, openModels, openCheckup, fixAction],
  );
}
