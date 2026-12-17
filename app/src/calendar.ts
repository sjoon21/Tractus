import { useEffect, useState } from "react";
import { api, type CalendarEvent } from "./api";
import { clock, t } from "./i18n";
import { isWindows } from "./platform";

export const POLL_MS = 60_000;
export const CAL_SECTION = t("캘린더");
export const CAL_CONNECT = t("캘린더 연결");
export const CAL_CONNECT_HINT = t("곧 시작하는 일정을 홈에 보여 주고, 그 일정 제목과 참석자 이름으로 녹음합니다. 일정은 이 Mac에서만 읽습니다.");
export const CAL_DISCONNECT = t("연결 끊기");
export const CAL_DENIED = t("캘린더 접근이 거부되어 있습니다. 시스템 설정에서 Tractus를 허용하세요.");
export const CAL_PRIVACY = t("시스템 설정 열기");
export const CAL_NO_PROMPT = t("macOS가 권한 창을 띄우지 않았습니다. 시스템 설정 › 개인정보 보호 및 보안 › 캘린더에서 Tractus를 허용하세요.");
export const CARD_LABEL = t("곧 시작하는 일정");
export const CARD_RECORD = t("이 일정으로 녹음");
export const PREPARE_MEMO = t("메모 준비");

const hm = (d: Date) => clock(d.getHours(), d.getMinutes());

export function eventWhen(ev: Pick<CalendarEvent, "start" | "end">, now: Date): string {
  const s = new Date(ev.start);
  const e = new Date(ev.end);
  const min = Math.ceil((s.getTime() - now.getTime()) / 60_000);
  const rel = min <= 0 ? t("진행 중") : min === 1 ? t("곧 시작") : t("{n}분 뒤", { n: min });
  return `${hm(s)}–${hm(e)} · ${rel}`;
}

export function attendeeLine(names: string[], show = 2): string | null {
  if (names.length === 0) return null;
  const head = names.slice(0, show).join(", ");
  return names.length > show ? t("{names} 외 {n}명", { names: head, n: names.length - show }) : head;
}

export function useNextEvent(): CalendarEvent | null {
  const [ev, setEv] = useState<CalendarEvent | null>(null);
  useEffect(() => {
    if (isWindows()) return;
    let on = true;
    const load = () => void api.calendarNext().then((list) => on && setEv(list[0] ?? null), () => on && setEv(null));
    load();
    const id = setInterval(load, POLL_MS);
    const vis = () => document.visibilityState === "visible" && load();
    document.addEventListener("visibilitychange", vis);
    return () => {
      on = false;
      clearInterval(id);
      document.removeEventListener("visibilitychange", vis);
    };
  }, []);
  return ev;
}
