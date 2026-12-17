import { t } from "../i18n";
import { ERROR_TEXT, exitSentence, JOB_ERROR, stderrTail } from "./jobs";

export type LiveEvent =
  | { event: "stage"; stage: string }
  | { event: "live"; kind: "partial" | "final"; id: string; start: number; end: number; text: string }
  | { event: "warning"; code: string; message: string }
  | { event: "error"; message: string; code?: string }
  | { event: "done" }
  | { event: "exit"; code: number | null; stderr: string };

export interface LiveLine {
  id: string;
  start: number;
  end: number;
  text: string;
}

export type LiveStatus = "off" | "loading" | "on" | "stopped" | "failed";

export interface LiveState {
  status: LiveStatus;
  finals: LiveLine[];
  partial: LiveLine | null;
  done: boolean;
  warnings: { code: string; message: string }[];
  error: string | null;
  errorCode: string | null;
}

export const IDLE_LIVE: LiveState = { status: "off", finals: [], partial: null, done: false, warnings: [], error: null, errorCode: null };

export const LIVE_CAP = 500;

const liveLine = ({ id, start, end, text }: LiveLine): LiveLine => ({ id, start, end, text });

export function liveReduce(s: LiveState, ev: LiveEvent): LiveState {
  switch (ev.event) {
    case "stage":
      return { ...s, status: ev.stage === "live" ? "on" : "loading" };
    case "live": {
      const line = liveLine(ev);
      if (ev.kind === "partial") return s.finals.some((f) => f.id === ev.id) ? s : { ...s, partial: line };
      const kept = s.finals.filter((f) => f.id !== ev.id);
      const finals = ev.text ? [...kept, line].sort((a, b) => a.start - b.start).slice(-LIVE_CAP) : kept;
      return { ...s, finals, partial: s.partial?.id === ev.id ? null : s.partial };
    }
    case "warning":
      return s.warnings.some((w) => w.code === ev.code) ? s : { ...s, warnings: [...s.warnings, { code: ev.code, message: ev.message }] };
    case "error":
      return { ...s, error: ev.message, errorCode: ev.code ?? null };
    case "done":
      return { ...s, done: true };
    case "exit": {
      const ok = ev.code === 0 && s.done;
      const fallback = exitSentence(t("실시간 변환이 예기치 않게 끝났습니다"), ev.code);
      return { ...s, status: ok ? "stopped" : "failed", partial: null, error: ok ? s.error : (s.error ?? stderrTail(ev.stderr, fallback)) };
    }
    default:
      return s;
  }
}

export const liveHalted = (s: LiveState, recording: boolean) => recording && (s.status === "failed" || s.status === "stopped");

export function liveHaltView(s: Pick<LiveState, "errorCode">): { text: string; note: string | null } {
  if (s.errorCode === "live_low_memory") return { text: ERROR_TEXT.live_low_memory, note: null };
  return { text: JOB_ERROR.live, note: (s.errorCode && ERROR_TEXT[s.errorCode]) || null };
}
