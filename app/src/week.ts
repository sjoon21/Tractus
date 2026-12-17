import { useEffect, useState } from "react";
import { api, type CalendarEvent, type MeetingInfo } from "./api";
import { POLL_MS } from "./calendar";
import { isMemo } from "./memo";
import { isWindows } from "./platform";

export function ymd(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

export function weekStart(d: Date): Date {
  const s = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  s.setDate(s.getDate() - ((s.getDay() + 6) % 7));
  return s;
}

export const addDays = (d: Date, n: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);

export const weekDays = (start: Date): string[] => Array.from({ length: 7 }, (_, i) => ymd(addDays(start, i)));

export type WeekEvent = CalendarEvent & { all_day?: boolean };
export type DayEvent = WeekEvent & { notes: MeetingInfo[] };
export type Day = { events: DayEvent[]; notes: MeetingInfo[] };

export function linked(ev: WeekEvent, n: Pick<MeetingInfo, "event">): boolean {
  const e = n.event;
  if (!e) return false;
  if (e.id) return e.id === ev.id && ymd(new Date(e.start)) === ymd(new Date(ev.start));
  return e.title === ev.title && new Date(e.start).getTime() === new Date(ev.start).getTime();
}

function eventDays(ev: WeekEvent): string[] {
  const start = new Date(ev.start);
  const last = new Date(Math.max(start.getTime(), new Date(ev.end).getTime() - 1));
  const out: string[] = [];
  for (let d = new Date(start.getFullYear(), start.getMonth(), start.getDate()); d <= last && out.length < 31; d = addDays(d, 1)) out.push(ymd(d));
  return out;
}

export function groupWeek(days: readonly string[], events: readonly WeekEvent[], notes: readonly MeetingInfo[]): Map<string, Day> {
  const map = new Map(days.map((d) => [d, { events: [], notes: [] } as Day]));
  const sorted = [...notes].sort((a, b) => a.created_at.localeCompare(b.created_at));
  const withEvent = sorted.filter((n) => n.event);
  const taken = new Set<string>();
  for (const ev of events) {
    const mine = withEvent.filter((n) => linked(ev, n));
    for (const n of mine) taken.add(n.id);
    for (const d of eventDays(ev)) map.get(d)?.events.push({ ...ev, notes: mine });
  }
  for (const n of sorted) if (!taken.has(n.id)) map.get(n.created_at.slice(0, 10))?.notes.push(n);
  return map;
}

export const dayNotes = (d: Day) => d.notes.length + d.events.reduce((k, e) => k + e.notes.length, 0);

export const recordable = (ev: WeekEvent, now: Date) => !ev.all_day && ymd(new Date(ev.start)) === ymd(now) && new Date(ev.end) > now;

export type EventAction = { kind: "prepare" } | { kind: "record-into"; note: MeetingInfo } | { kind: "record-new" };
export function eventAction(ev: WeekEvent, notes: readonly MeetingInfo[]): EventAction {
  const mine = notes.filter((n) => linked(ev, n));
  if (!mine.length) return { kind: "prepare" };
  const memo = mine.filter(isMemo).sort((a, b) => b.created_at.localeCompare(a.created_at))[0];
  return memo ? { kind: "record-into", note: memo } : { kind: "record-new" };
}

export const preparable = (ev: WeekEvent, now: Date) => !ev.all_day && new Date(ev.end) > now;

export function useWeekEvents(from: string): WeekEvent[] {
  const [events, setEvents] = useState<WeekEvent[]>([]);
  useEffect(() => {
    if (isWindows()) return;
    let on = true;
    const load = () => void api.calendarWeek(from).then((list) => on && setEvents(list), () => on && setEvents([]));
    load();
    const id = setInterval(load, POLL_MS);
    const vis = () => document.visibilityState === "visible" && load();
    document.addEventListener("visibilitychange", vis);
    return () => {
      on = false;
      clearInterval(id);
      document.removeEventListener("visibilitychange", vis);
    };
  }, [from]);
  return events;
}
