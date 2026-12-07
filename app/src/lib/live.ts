// 실시간 자막 미리보기 상태 리듀서 및 일시 중지 안내.
import { t } from "../i18n";
import { ERROR_TEXT, exitSentence, JOB_ERROR, stderrTail } from "./jobs";

// ── 실시간 자막 (Phase 7.2, docs/desktop.md §2.8). 미리보기일 뿐 저장하지 않는다: 녹음이 끝나면 정식 전사가 다시 만든다 ──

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

/** off: 프로세스가 없다 (설정이 꺼져 있거나 아직 녹음 전). stopped: 정지 명령으로 끝남(done + exit 0). failed: 그 밖의 종료 */
export type LiveStatus = "off" | "loading" | "on" | "stopped" | "failed";

export interface LiveState {
  status: LiveStatus;
  finals: LiveLine[];
  /** 말하는 중인 발화. 같은 id의 다음 partial·final이 바꾼다 */
  partial: LiveLine | null;
  done: boolean;
  warnings: { code: string; message: string }[];
  error: string | null;
  errorCode: string | null;
}

export const IDLE_LIVE: LiveState = { status: "off", finals: [], partial: null, done: false, warnings: [], error: null, errorCode: null };

/** 화면에 남기는 확정 줄 수. 긴 회의에서 DOM이 끝없이 커지지 않게 (정식 전사는 녹음이 끝난 뒤에 따로 만든다) */
export const LIVE_CAP = 500;

const liveLine = ({ id, start, end, text }: LiveLine): LiveLine => ({ id, start, end, text });

export function liveReduce(s: LiveState, ev: LiveEvent): LiveState {
  switch (ev.event) {
    case "stage":
      return { ...s, status: ev.stage === "live" ? "on" : "loading" };
    case "live": {
      const line = liveLine(ev);
      if (ev.kind === "partial") return s.finals.some((f) => f.id === ev.id) ? s : { ...s, partial: line }; // 이미 확정된 발화의 늦은 partial
      // 빈 final은 "그 id의 줄을 지워라"다 (docs/desktop.md §2.8)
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
      // 확정되지 않은 partial은 버린다
      const ok = ev.code === 0 && s.done;
      const fallback = exitSentence(t("실시간 변환이 예기치 않게 끝났습니다"), ev.code);
      return { ...s, status: ok ? "stopped" : "failed", partial: null, error: ok ? s.error : (s.error ?? stderrTail(ev.stderr, fallback)) };
    }
    default:
      return s;
  }
}

/** "실시간 변환이 일시 중지되었습니다" 안내를 띄울지. 앱은 녹음 단계를 벗어난 뒤에야 stop을 보내므로,
 *  녹음 중의 종료는 정상 종료(SIGTERM → done + exit 0)라도 예상 밖이다 */
export const liveHalted = (s: LiveState, recording: boolean) => recording && (s.status === "failed" || s.status === "stopped");

/**
 * 멈춘 실시간 변환 안내의 문장. 메모리 부족(live_low_memory)은 멈춘 것이 아니라 처음부터 켜지 않은 것이라 '일시 중지' 말 없이 그 문장만 보인다
 * (앱에서 억지로 켤 길은 없다: 녹음은 정상 진행되고 종료 후 변환한다). 그 밖에는 '일시 중지' + 코드 문장(있으면)
 */
export function liveHaltView(s: Pick<LiveState, "errorCode">): { text: string; note: string | null } {
  if (s.errorCode === "live_low_memory") return { text: ERROR_TEXT.live_low_memory, note: null };
  return { text: JOB_ERROR.live, note: (s.errorCode && ERROR_TEXT[s.errorCode]) || null };
}
