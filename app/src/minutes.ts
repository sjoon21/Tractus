import { t } from "./i18n";

export const MINUTES_KEY = "minutes";
export const MINUTES_NAME = t("회의록"); // words-ok: 회의록은 문서 이름 (WORDS.md §1)

export interface MLine {
  text: string;
  segment_ids: string[];
  unverified?: string[];
}
export interface MDetail extends MLine {
  children: MLine[];
}
export interface MPoint {
  label: string;
  details: MDetail[];
}
export interface MTopic {
  title: string;
  open: boolean;
  background: MLine[];
  discussed: MLine[];
  agreed: MLine[];
  points: MPoint[];
  approach: MLine[];
}
export interface MAction extends MLine {
  team: string | null;
  owner: string | null;
  due: string | null;
  note: string | null;
}
export interface Minutes {
  agenda: string;
  summary: MLine[];
  topics: MTopic[];
  actions: MAction[];
  next_meeting: MLine[];
}
export interface MinutesShown {
  minutes: Minutes;
  attendees: string[];
  title: string;
  generated_at: string | null;
  edited_at: string | null;
  markdown: string;
  short: string;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const str = (v: unknown) => (typeof v === "string" ? v : "");
const strOrNull = (v: unknown) => (typeof v === "string" && v.trim() ? v : null);
const arr = (v: unknown) => (Array.isArray(v) ? v : []);

function line(v: unknown): MLine | null {
  if (!isObj(v) || typeof v.text !== "string") return null;
  const ids = arr(v.segment_ids).filter((x): x is string => typeof x === "string");
  const nums = arr(v.unverified).filter((x): x is string => typeof x === "string");
  return { text: v.text, segment_ids: ids, ...(nums.length ? { unverified: nums } : {}) };
}
const lines = (v: unknown): MLine[] => arr(v).map(line).filter((x): x is MLine => x !== null);

export function parseShown(raw: unknown): MinutesShown | null {
  if (!isObj(raw) || !isObj(raw.minutes)) return null;
  const m = raw.minutes;
  return {
    minutes: {
      agenda: str(m.agenda),
      summary: lines(m.summary),
      topics: arr(m.topics).filter(isObj).map((tp) => ({
        title: str(tp.title),
        open: tp.open === true,
        background: lines(tp.background),
        discussed: lines(tp.discussed),
        agreed: lines(tp.agreed),
        points: arr(tp.points).filter(isObj).map((p) => ({
          label: str(p.label),
          details: arr(p.details).filter(isObj).map((d) => ({ ...(line(d) ?? { text: "", segment_ids: [] }), children: lines(d.children) })),
        })),
        approach: lines(tp.approach),
      })),
      actions: arr(m.actions).filter(isObj).map((a) => ({ ...(line(a) ?? { text: "", segment_ids: [] }), team: strOrNull(a.team), owner: strOrNull(a.owner), due: strOrNull(a.due), note: strOrNull(a.note) })),
      next_meeting: lines(m.next_meeting),
    },
    attendees: arr(raw.attendees).filter((x): x is string => typeof x === "string"),
    title: str(raw.title),
    generated_at: strOrNull(raw.generated_at),
    edited_at: strOrNull(raw.edited_at),
    markdown: str(raw.markdown),
    short: str(raw.short),
  };
}

export type LinePath =
  | { kind: "agenda" }
  | { kind: "summary"; i: number }
  | { kind: "title"; topic: number }
  | { kind: "background" | "discussed" | "agreed" | "approach"; topic: number; i: number }
  | { kind: "detail"; topic: number; point: number; i: number }
  | { kind: "child"; topic: number; point: number; i: number; child: number }
  | { kind: "action"; i: number }
  | { kind: "next"; i: number };

const withText = <T extends MLine>(x: T, text: string): T => ({ ...x, text });
const replaceAt = <T>(xs: T[], i: number, f: (x: T) => T): T[] => xs.map((x, n) => (n === i ? f(x) : x));

export function setLine(m: Minutes, p: LinePath, text: string): Minutes {
  const topic = (i: number, f: (tp: MTopic) => MTopic) => ({ ...m, topics: replaceAt(m.topics, i, f) });
  switch (p.kind) {
    case "agenda":
      return { ...m, agenda: text };
    case "summary":
      return { ...m, summary: replaceAt(m.summary, p.i, (x) => withText(x, text)) };
    case "title":
      return topic(p.topic, (tp) => ({ ...tp, title: text }));
    case "background":
    case "discussed":
    case "agreed":
    case "approach":
      return topic(p.topic, (tp) => ({ ...tp, [p.kind]: replaceAt(tp[p.kind], p.i, (x) => withText(x, text)) }));
    case "detail":
      return topic(p.topic, (tp) => ({ ...tp, points: replaceAt(tp.points, p.point, (pt) => ({ ...pt, details: replaceAt(pt.details, p.i, (d) => withText(d, text)) })) }));
    case "child":
      return topic(p.topic, (tp) => ({
        ...tp,
        points: replaceAt(tp.points, p.point, (pt) => ({ ...pt, details: replaceAt(pt.details, p.i, (d) => ({ ...d, children: replaceAt(d.children, p.child, (c) => withText(c, text)) })) })),
      }));
    case "action":
      return { ...m, actions: replaceAt(m.actions, p.i, (a) => withText(a, text)) };
    case "next":
      return { ...m, next_meeting: replaceAt(m.next_meeting, p.i, (x) => withText(x, text)) };
  }
}

export function setActionField(m: Minutes, i: number, field: "who" | "due", value: string): Minutes {
  const v = value.trim() || null;
  return { ...m, actions: replaceAt(m.actions, i, (a) => (field === "who" ? { ...a, owner: v, team: null } : { ...a, due: v })) };
}

export const whoOf = (a: MAction) => [a.team, a.owner].filter(Boolean).join(" · ");

export const missing = (m: Minutes) => m.actions.filter((a) => !whoOf(a) || !a.due).length;
