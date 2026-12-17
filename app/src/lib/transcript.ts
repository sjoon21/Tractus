import { locale, t } from "../i18n";

export interface Segment {
  id: string;
  start: number;
  end: number;
  text: string;
  corrected_text?: string | null;
  corrected_by?: string | null;
  speaker?: string | null;
  words?: Word[] | null;
  line?: number;
}

export interface Word {
  text: string;
  start: number;
  end: number;
  approx?: boolean;
}

export interface Memo {
  t: number;
  kind: "memo" | "bookmark" | string;
  text: string | null;
}

export interface NoteMemoLine {
  id: string;
  line: number;
  text: string;
}

export interface NoteMemo {
  body: string;
  lines: NoteMemoLine[];
}

export const isMemoLineId = (id: string): boolean => /^m\d{4,}$/.test(id);

export function fmtTime(sec: number): string {
  const s = Math.max(0, Math.floor(sec || 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

export function parseHms(hms: string): number {
  const parts = hms.split(":").map(Number);
  if (parts.length < 2 || parts.length > 3 || parts.some((n) => !Number.isFinite(n))) return 0;
  return parts.reduce((acc, n) => acc * 60 + n, 0);
}

export function segmentIndexAt(segments: { start: number }[], t: number): number {
  let lo = 0;
  let hi = segments.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (segments[mid].start <= t) {
      found = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return found;
}

export const MIN_WORD_SPAN = 0.12;

export interface WordClock {
  starts: number[];
  end: number;
}

const clocks = new WeakMap<Word[], WordClock>();

export function wordClock(words: Word[]): WordClock {
  const cached = clocks.get(words);
  if (cached) return cached;
  const starts: number[] = [];
  let end = 0;
  for (let i = 0; i < words.length; ) {
    const base = words[i].start;
    let j = i + 1;
    while (j < words.length && words[j].start <= base) j++;
    const n = j - i;
    const from = Math.max(base, starts.length ? starts[starts.length - 1] : base);
    const groupEnd = words.slice(i, j).reduce((m, w) => Math.max(m, w.end), base);
    const span = j < words.length ? Math.max(words[j].start - from, 0) : Math.max(groupEnd - from, MIN_WORD_SPAN * n);
    for (let k = 0; k < n; k++) starts.push(from + (span * k) / n);
    end = from + span;
    i = j;
  }
  const clock = { starts, end };
  clocks.set(words, clock);
  return clock;
}

export function wordIndexAt(words: Word[], t: number): number {
  const { starts } = wordClock(words);
  let lo = 0;
  let hi = starts.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (starts[mid] <= t) {
      found = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return found;
}

export const tokenOffsets = (text: string): { start: number; end: number }[] => [...text.matchAll(/\S+/g)].map((m) => ({ start: m.index, end: m.index + m[0].length }));

export function usableWords(seg: Segment): Word[] | null {
  const words = seg.words;
  if (!Array.isArray(words) || !words.length) return null;
  const tokens = segText(seg).match(/\S+/g) ?? [];
  return words.length === tokens.length && words.every((w, i) => w.text === tokens[i]) ? words : null;
}

export function clickSeekTime(seg: Segment, offset: number | null): number {
  const words = offset === null ? null : usableWords(seg);
  if (!words || offset === null) return seg.start;
  const k = tokenOffsets(segText(seg)).findLastIndex((o) => o.start <= offset);
  return k < 0 || words[k].approx ? seg.start : wordClock(words).starts[k];
}

export type Row = { kind: "seg"; seg: Segment; index: number; turnStart?: boolean; flow?: boolean } | { kind: "memo"; memo: Memo };

export const FLOW_GAP_S = 2;

export function interleave(segments: Segment[], memos: Memo[]): Row[] {
  const sorted = [...memos].sort((a, b) => a.t - b.t);
  const rows: Row[] = [];
  let j = 0;
  segments.forEach((seg, index) => {
    while (j < sorted.length && sorted[j].t < seg.start) rows.push({ kind: "memo", memo: sorted[j++] });
    rows.push({ kind: "seg", seg, index });
  });
  while (j < sorted.length) rows.push({ kind: "memo", memo: sorted[j++] });
  return rows;
}

export const segText = (s: Segment): string => s.corrected_text ?? s.text;

export function transcriptRows(segments: Segment[], memos: Memo[], only: string | null): Row[] {
  const rows: Row[] = only === null ? interleave(segments, memos) : segments.flatMap((seg, index) => (seg.speaker === only ? [{ kind: "seg" as const, seg, index }] : []));
  return rows.map((r, i) => {
    if (r.kind !== "seg") return r;
    const prev = rows[i - 1];
    const same = prev?.kind === "seg" && prev.index === r.index - 1 && (prev.seg.speaker ?? null) === (r.seg.speaker ?? null);
    return { ...r, turnStart: !same, flow: same && prev.kind === "seg" && r.seg.start - prev.seg.end < FLOW_GAP_S };
  });
}

export function evidenceStart(segmentIds: string[], starts: Map<string, number>): number | null {
  const ts = segmentIds.map((id) => starts.get(id)).filter((t): t is number => t !== undefined);
  return ts.length ? Math.min(...ts) : null;
}

export function evidenceLabel(segmentIds: string[], starts: Map<string, number>, memoLines?: Map<string, number>): string | null {
  const start = evidenceStart(segmentIds, starts);
  const line = Math.min(...segmentIds.flatMap((id) => memoLines?.get(id) ?? []));
  const parts = [start !== null && fmtTime(start), Number.isFinite(line) && t("메모 {line}번째 줄", { line })].filter(Boolean);
  return parts.length ? parts.join(", ") : null;
}

export class DetailedError extends Error {
  constructor(
    message: string,
    readonly detail: string | null,
  ) {
    super(message);
  }
}

export function parseToolResult<T>(result: unknown): T {
  const r = (result ?? {}) as { isError?: boolean; structuredContent?: T; content?: { type: string; text?: string }[] };
  const text = r.content?.find((c) => c.type === "text")?.text;
  if (r.isError) throw new DetailedError(t("검색하지 못했습니다"), text?.replace(/^Error executing tool \w+: /, "") || null);
  if (r.structuredContent !== undefined) return r.structuredContent;
  if (text === undefined) throw new Error(t("검색 결과를 읽지 못했습니다"));
  return JSON.parse(text) as T;
}

export function statusLine(st: { meetings: number; indexed_chunks: number; vectors: number; vector_search: boolean }): string {
  const n = st.meetings;
  if (!st.vector_search) return t("스마트 검색 엔진이 변환 엔진 위치에 없어 단어 일치로만 찾습니다 (노트 {n}개)", { n });
  if (st.vectors < st.indexed_chunks) return t("일부 노트가 아직 스마트 검색에 포함되지 않았습니다. 터미널에서 tractus index를 실행하세요 (노트 {n}개)", { n });
  return t("스마트 검색 준비 완료 (노트 {n}개)", { n });
}

export interface DayGroup<T> {
  day: string;
  items: T[];
}

export function groupByDay<T extends { created_at: string }>(items: T[]): DayGroup<T>[] {
  const groups: DayGroup<T>[] = [];
  for (const item of items) {
    const day = item.created_at.slice(0, 10) || t("날짜 없음");
    const last = groups[groups.length - 1];
    if (last?.day === day) last.items.push(item);
    else groups.push({ day, items: [item] });
  }
  return groups;
}

export function dayParts(day: string): { month: string; day: string; weekday: string } {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (!m) return { month: "", day: day, weekday: "" };
  const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
  const date = new Date(Date.UTC(y, mo - 1, d));
  const fmt = (o: Intl.DateTimeFormatOptions) => date.toLocaleDateString(locale(), { ...o, timeZone: "UTC" });
  return { month: fmt({ year: "numeric", month: "long" }), day: String(d), weekday: fmt({ weekday: "short" }) };
}

export function highlight(text: string, query: string): { text: string; hit: boolean }[] {
  const terms = query.split(/\s+/).filter(Boolean).map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  if (!terms.length) return [{ text, hit: false }];
  const re = new RegExp(`(${terms.join("|")})`, "gi");
  return text
    .split(re)
    .filter((p) => p !== "")
    .map((p) => ({ text: p, hit: terms.some((t) => new RegExp(`^${t}$`, "i").test(p)) }));
}

export function levelFraction(db: number | null | undefined): number {
  if (db === null || db === undefined || !Number.isFinite(db)) return 0;
  return Math.min(1, Math.max(0, (db + 60) / 60));
}

export const STAGE_LABEL: Record<string, string> = {
  decode: t("음성 파일 불러오는 중…"),
  vad: t("목소리 구간 분석 중…"),
  diarize: t("말하는 사람 구분 중…"),
  voices: t("등록된 참석자 확인 중…"),
  encode: t("음성 파일 압축 보관 중…"),
  load_model: t("변환 엔진 시작하는 중…"),
  transcribe: t("음성을 글로 변환하는 중…"),
  align: t("단어 싱크 맞추는 중…"),
  index: t("스마트 검색 준비 중…"),
  summarize: t("핵심 내용 요약 중…"),
  wait_convert: t("앞선 변환이 끝나면 시작합니다"),
  live_load: t("실시간 변환 준비 중…"),
  live: t("실시간 텍스트 변환"),
};

export const STAGE_FALLBACK = t("준비 중…");

export function isTypingTarget(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  return el.isContentEditable || el.closest("[contenteditable]:not([contenteditable=false])") !== null || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName);
}

