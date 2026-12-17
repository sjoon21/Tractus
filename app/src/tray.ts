import type { CalendarEvent } from "./api";
import { isRecLive, type RecPhase } from "./lib";

export type TrayPhase = "idle" | "recording" | "paused" | "converting";

export interface TrayRecent {
  id: string;
  title: string;
}

export interface TrayPayload {
  phase: TrayPhase;
  started_at_ms?: number;
  elapsed_ms?: number;
  progress_pct?: number;
  can_record: boolean;
  can_bookmark: boolean;
  muted?: boolean;
  recent: TrayRecent[];
}

export type TrayWire = Omit<TrayPayload, "recent"> & { recent?: TrayRecent[] };

export const TRAY_RECENT_MAX = 5;

interface NoteLike {
  id: string;
  title: string;
  created_at: string;
  updated_at?: string;
}

const stamp = (n: NoteLike): number => {
  const t = Date.parse(n.updated_at ?? n.created_at);
  return Number.isNaN(t) ? 0 : t;
};

export function recentNotes(notes: readonly NoteLike[]): TrayRecent[] {
  return notes
    .map((n, i) => ({ n, i, t: stamp(n) }))
    .sort((a, b) => b.t - a.t || a.i - b.i)
    .slice(0, TRAY_RECENT_MAX)
    .map(({ n }) => ({ id: n.id, title: n.title }));
}

export interface TrayInput {
  rec: { phase: RecPhase; muted?: boolean };
  startedAtMs: number | null;
  elapsedSec?: number;
  job: { running: boolean; done: number; total: number };
  waiting: boolean;
  importing: { active: boolean; done: number; total: number };
  recordOk: boolean;
  recordBlocked?: boolean;
  notes: readonly NoteLike[];
}

export function deriveTrayState(i: TrayInput): TrayPayload {
  const recent = recentNotes(i.notes);
  const { phase } = i.rec;
  const muted = i.rec.muted ? { muted: true } : {};
  if (phase === "recording") {
    return { phase: "recording", ...(i.startedAtMs !== null && { started_at_ms: i.startedAtMs }), can_record: false, can_bookmark: true, ...muted, recent };
  }
  if (phase === "paused") return { phase: "paused", elapsed_ms: Math.max(0, Math.round((i.elapsedSec ?? 0) * 1000)), can_record: false, can_bookmark: true, ...muted, recent };
  if (phase === "starting") return { phase: "recording", can_record: false, can_bookmark: false, recent };
  if (phase === "stopping" || i.job.running || i.waiting) {
    const pct = i.job.running && i.job.total > 0 ? Math.min(100, Math.round((i.job.done / i.job.total) * 100)) : undefined;
    return { phase: "converting", ...(pct !== undefined && { progress_pct: pct }), can_record: phase !== "stopping" && !i.recordBlocked && i.recordOk, can_bookmark: false, recent };
  }
  if (i.importing.active) {
    const { done, total } = i.importing;
    const pct = total > 0 ? Math.min(100, Math.round((done / total) * 100)) : undefined;
    return { phase: "converting", ...(pct !== undefined && { progress_pct: pct }), can_record: i.recordOk, can_bookmark: false, recent };
  }
  return { phase: "idle", can_record: i.recordOk, can_bookmark: false, recent };
}

export function createTraySender(send: (p: TrayWire) => Promise<void> | void): (p: TrayPayload) => boolean {
  let lastRest: string | null = null;
  let lastRecent: string | null = null;
  return (p) => {
    const { recent, ...rest } = p;
    const restKey = JSON.stringify(rest);
    const recentKey = JSON.stringify(recent);
    if (restKey === lastRest && recentKey === lastRecent) return false;
    const wire: TrayWire = recentKey === lastRecent ? rest : p;
    lastRest = restKey;
    lastRecent = recentKey;
    const forget = () => {
      lastRest = lastRecent = null;
    };
    try {
      void Promise.resolve(send(wire)).catch(forget);
    } catch {
      forget();
    }
    return true;
  };
}

export type TrayRoute = { kind: "start" } | { kind: "call"; event: CalendarEvent | null } | { kind: "pause" } | { kind: "resume" } | { kind: "mute" } | { kind: "unmute" } | { kind: "stop" } | { kind: "bookmark" } | { kind: "open"; id: string; segId?: string };

const REC_ACTIVE = new Set<RecPhase>(["starting", "recording", "paused", "stopping"]);

export function routeTrayAction(raw: unknown, s: { recPhase: RecPhase; transcribing: boolean }): TrayRoute | null {
  if (typeof raw !== "object" || raw === null) return null;
  const { action, id } = raw as { action?: unknown; id?: unknown };
  switch (action) {
    case "record_start":
      return REC_ACTIVE.has(s.recPhase) || s.transcribing ? null : { kind: "start" };
    case "record_call": {
      if (REC_ACTIVE.has(s.recPhase) || s.transcribing) return null;
      const ev = (raw as { event?: unknown }).event as Partial<CalendarEvent> | null | undefined;
      const ok = !!ev && typeof ev === "object" && typeof ev.id === "string" && typeof ev.title === "string" && typeof ev.start === "string" && typeof ev.end === "string";
      return { kind: "call", event: ok ? { id: ev.id!, title: ev.title!, start: ev.start!, end: ev.end!, calendar: typeof ev.calendar === "string" ? ev.calendar : "", attendees: Array.isArray(ev.attendees) ? ev.attendees.filter((a): a is string => typeof a === "string") : [] } : null };
    }
    case "record_pause":
      return s.recPhase === "recording" ? { kind: "pause" } : null;
    case "record_resume":
      return s.recPhase === "paused" ? { kind: "resume" } : null;
    case "record_mute":
      return isRecLive(s.recPhase) ? { kind: "mute" } : null;
    case "record_unmute":
      return isRecLive(s.recPhase) ? { kind: "unmute" } : null;
    case "record_stop":
      return isRecLive(s.recPhase) ? { kind: "stop" } : null;
    case "bookmark":
      return isRecLive(s.recPhase) ? { kind: "bookmark" } : null;
    case "open_note": {
      const { segId } = raw as { segId?: unknown };
      return typeof id === "string" && id !== "" ? { kind: "open", id, ...(typeof segId === "string" && { segId }) } : null;
    }
    default:
      return null;
  }
}
