// 세그먼트·단어 타이밍·행 조합·근거·검색 하이라이트 등 노트 표시 순수 로직.
import { locale, t } from "../i18n";

export interface Segment {
  id: string;
  start: number;
  end: number;
  text: string;
  corrected_text?: string | null;
  /** "ai": 받은 AI 다듬기 제안. 사람이 고친 문장·원문은 없다 */
  corrected_by?: string | null;
  /** "S1"… schema_version 1이나 화자 분리를 끈 회의는 없거나 null */
  speaker?: string | null;
  /** 단어 타이밍 (Phase 6.1, `tractus align`). 표시 텍스트의 공백 토큰과 1:1. 없거나 정렬 전이면 null */
  words?: Word[] | null;
  /** 메모 노트: 본문의 줄 번호 (1부터, 빈 줄 포함). 인용 칩 `n번째 줄` */
  line?: number;
}

/** 시각은 회의 기준 절대 초. approx: 문장을 고친 뒤 보간한 시각 */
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

/** 녹음 노트에 사용자가 직접 적은 메모의 한 줄 (본문의 비어 있지 않은 줄). id는 `m0003`: 녹음 대화(`s0012`)와 따로 센다 */
export interface NoteMemoLine {
  id: string;
  /** 본문의 1부터 세는 줄 번호 (빈 줄 포함) */
  line: number;
  text: string;
}

/** 녹음 노트의 메모 (transcript.json `memo`). 녹음 중 남기는 메모·북마크(`Memo`)와는 다르다 */
export interface NoteMemo {
  body: string;
  lines: NoteMemoLine[];
}

/** 녹음 노트 메모의 줄 ID인가 (`m0003`). 메모 노트의 줄은 대화처럼 `s0003`이다 */
export const isMemoLineId = (id: string): boolean => /^m\d{4,}$/.test(id);

/** 초 → "4:05", 한 시간이 넘으면 "1:02:03". */
export function fmtTime(sec: number): string {
  const s = Math.max(0, Math.floor(sec || 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** "00:05:31" 또는 "05:31" → 331. 형식이 틀리면 0. */
export function parseHms(hms: string): number {
  const parts = hms.split(":").map(Number);
  if (parts.length < 2 || parts.length > 3 || parts.some((n) => !Number.isFinite(n))) return 0;
  return parts.reduce((acc, n) => acc * 60 + n, 0);
}

/** t초에 재생 중인 세그먼트: start <= t인 마지막 세그먼트(발화 사이 공백에서도 직전 세그먼트를 유지). 첫 세그먼트 전이면 -1. */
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

/** 단어 하나가 화면에서 최소로 보이는 시간(초). 시작이 같은 단어와 길이 0인 단어도 이만큼은 칠해진다 */
export const MIN_WORD_SPAN = 0.12;

/** 가라오케용 단어 시각: starts[k]는 k번째 단어를 칠하기 시작할 시각(오름차순), end는 마지막 단어를 칠하는 끝 시각 */
export interface WordClock {
  starts: number[];
  end: number;
}

const clocks = new WeakMap<Word[], WordClock>();

/**
 * 단어 시각을 칠하기 좋게 다듬는다 (한 번 만들면 단어 배열마다 캐시한다). 코어가 시작이 같은 단어를 내는 경우가 있다
 * (실제 노트에 132쌍): 그대로 이진 탐색하면 앞 단어는 한 번도 칠해지지 않는다. 시작이 같은 단어 묶음은 다음 다른 시작 시각까지를
 * 균등하게 나눠 차례로 칠한다. 마지막 묶음은 끝 시각까지, 길이가 0이면 단어마다 MIN_WORD_SPAN만큼 칠한다.
 */
export function wordClock(words: Word[]): WordClock {
  const cached = clocks.get(words);
  if (cached) return cached;
  const starts: number[] = [];
  let end = 0;
  for (let i = 0; i < words.length; ) {
    const base = words[i].start;
    let j = i + 1;
    while (j < words.length && words[j].start <= base) j++; // 같은(또는 거꾸로 온) 시작은 한 묶음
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

/** t초의 단어: 칠하기 시작한 시각(wordClock)이 t 이하인 마지막 단어. 첫 단어 전이면 -1. 이진 탐색이라 O(log n) */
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

/** 공백으로 나눈 토큰의 글자 위치 (코어 seg_text(s).split()과 같은 토큰). 가라오케 Range와 단어 클릭에 쓴다 */
export const tokenOffsets = (text: string): { start: number; end: number }[] => [...text.matchAll(/\S+/g)].map((m) => ({ start: m.index, end: m.index + m[0].length }));

/** 표시 텍스트와 단어 수·글자가 맞을 때만 단어 타이밍을 쓴다. 저장 중인 편집(낙관적 반영)이면 어긋나므로 세그먼트 단위로 돌아간다 */
export function usableWords(seg: Segment): Word[] | null {
  const words = seg.words;
  if (!Array.isArray(words) || !words.length) return null;
  const tokens = segText(seg).match(/\S+/g) ?? [];
  return words.length === tokens.length && words.every((w, i) => w.text === tokens[i]) ? words : null;
}

/** 문장의 offset번째 글자를 눌렀을 때 이동할 시각: 그 단어의 시작. 단어 타이밍이 없거나, 단어 밖이거나, 보간한 단어면 세그먼트 시작 */
export function clickSeekTime(seg: Segment, offset: number | null): number {
  const words = offset === null ? null : usableWords(seg);
  if (!words || offset === null) return seg.start;
  const k = tokenOffsets(segText(seg)).findLastIndex((o) => o.start <= offset);
  return k < 0 || words[k].approx ? seg.start : wordClock(words).starts[k];
}

export type Row = { kind: "seg"; seg: Segment; index: number; turnStart?: boolean; flow?: boolean } | { kind: "memo"; memo: Memo };

/** 같은 사람의 말이 이 시간(초) 안에 이어지면 한 문단으로 읽히게 붙여 그린다 (시각을 숨기고 위 간격을 없앤다) */
export const FLOW_GAP_S = 2;

/** 전사 세그먼트와 메모·북마크를 시각 순으로 합친다. 같은 시각이면 세그먼트가 먼저다. */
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

/** 표시 텍스트: 사용자가 고친 문장(corrected_text)이 있으면 그것, 없으면 원문. 코어 store.seg_text와 같다. */
export const segText = (s: Segment): string => s.corrected_text ?? s.text;

/**
 * 화면에 그릴 행. only가 있으면 그 화자의 세그먼트만(메모는 숨김). index는 원래 위치 그대로다(재생 위치 강조용).
 * turnStart: 바로 앞 행이 같은 화자의 바로 앞 세그먼트가 아니면 새 발언이다 — 이름은 발언마다 한 번만 보인다.
 * flow: 같은 발언 안에서 앞 줄 끝과 FLOW_GAP_S 안에 이어진 줄 — 문단처럼 붙여 그린다 (데이터는 그대로, 줄마다 누르기·고치기는 같다).
 */
export function transcriptRows(segments: Segment[], memos: Memo[], only: string | null): Row[] {
  const rows: Row[] = only === null ? interleave(segments, memos) : segments.flatMap((seg, index) => (seg.speaker === only ? [{ kind: "seg" as const, seg, index }] : []));
  return rows.map((r, i) => {
    if (r.kind !== "seg") return r;
    const prev = rows[i - 1];
    const same = prev?.kind === "seg" && prev.index === r.index - 1 && (prev.seg.speaker ?? null) === (r.seg.speaker ?? null);
    return { ...r, turnStart: !same, flow: same && prev.kind === "seg" && r.seg.start - prev.seg.end < FLOW_GAP_S };
  });
}

/** 요약 항목의 근거 세그먼트 중 가장 이른 시각. 없으면 null. */
export function evidenceStart(segmentIds: string[], starts: Map<string, number>): number | null {
  const ts = segmentIds.map((id) => starts.get(id)).filter((t): t is number => t !== undefined);
  return ts.length ? Math.min(...ts) : null;
}

/** 근거 표시: 가장 이른 시각(`1:05`)과 메모의 가장 이른 줄(`메모 3번째 줄`)을 쉼표로. 둘 다 없으면 null. 요약 복사·PDF가 쓴다 */
export function evidenceLabel(segmentIds: string[], starts: Map<string, number>, memoLines?: Map<string, number>): string | null {
  const start = evidenceStart(segmentIds, starts);
  const line = Math.min(...segmentIds.flatMap((id) => memoLines?.get(id) ?? []));
  const parts = [start !== null && fmtTime(start), Number.isFinite(line) && t("메모 {line}번째 줄", { line })].filter(Boolean);
  return parts.length ? parts.join(", ") : null;
}

/** 화면 문장(message)과 원래 문구(detail). 오류 줄·토스트가 detail을 접힌 '자세히'에 넣는다 (WORDS.md §4.7) */
export class DetailedError extends Error {
  constructor(
    message: string,
    readonly detail: string | null,
  ) {
    super(message);
  }
}

/** MCP tools/call result → 구조화 결과. isError면 "검색하지 못했습니다" + 서버 메시지(자세히)로 예외를 던진다. */
export function parseToolResult<T>(result: unknown): T {
  const r = (result ?? {}) as { isError?: boolean; structuredContent?: T; content?: { type: string; text?: string }[] };
  const text = r.content?.find((c) => c.type === "text")?.text;
  if (r.isError) throw new DetailedError(t("검색하지 못했습니다"), text?.replace(/^Error executing tool \w+: /, "") || null);
  if (r.structuredContent !== undefined) return r.structuredContent;
  if (text === undefined) throw new Error(t("검색 결과를 읽지 못했습니다"));
  return JSON.parse(text) as T;
}

/** 스마트 검색 상태 줄 (WORDS.md §4.6). MCP status.hint는 에이전트용이라 보이지 않고, 필드로 문장을 고른다 */
export function statusLine(st: { meetings: number; indexed_chunks: number; vectors: number; vector_search: boolean }): string {
  const n = st.meetings;
  if (!st.vector_search) return t("스마트 검색 엔진(qwen3-embedding-0.6b-8bit)이 변환 엔진 위치에 없어 단어 일치로만 찾습니다 (노트 {n}개)", { n });
  if (st.vectors < st.indexed_chunks) return t("일부 노트가 아직 스마트 검색에 포함되지 않았습니다. 터미널에서 tractus index를 실행하세요 (노트 {n}개)", { n });
  return t("스마트 검색 준비 완료 (노트 {n}개)", { n });
}

export interface DayGroup<T> {
  day: string; // YYYY-MM-DD
  items: T[];
}

/** 이미 최신순인 목록을 회의 날짜(created_at의 앞 10자, 회의 현지 날짜)별로 묶는다. */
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

/** "2026-10-02" → { month: "2026년 10월", day: "2", weekday: "금" } (영어: October 2026, Fri) */
export function dayParts(day: string): { month: string; day: string; weekday: string } {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (!m) return { month: "", day: day, weekday: "" };
  const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
  const date = new Date(Date.UTC(y, mo - 1, d));
  const fmt = (o: Intl.DateTimeFormatOptions) => date.toLocaleDateString(locale(), { ...o, timeZone: "UTC" });
  return { month: fmt({ year: "numeric", month: "long" }), day: String(d), weekday: fmt({ weekday: "short" }) };
}

/** 질의 단어를 표시용으로 나눈다. <mark>로 감싸려고 쓴다(innerHTML 없이). */
export function highlight(text: string, query: string): { text: string; hit: boolean }[] {
  const terms = query.split(/\s+/).filter(Boolean).map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  if (!terms.length) return [{ text, hit: false }];
  const re = new RegExp(`(${terms.join("|")})`, "gi");
  return text
    .split(re)
    .filter((p) => p !== "")
    .map((p) => ({ text: p, hit: terms.some((t) => new RegExp(`^${t}$`, "i").test(p)) }));
}

/** dBFS(-60..0) → 0..1 미터 비율. null(트랙 없음)은 0. */
export function levelFraction(db: number | null | undefined): number {
  if (db === null || db === undefined || !Number.isFinite(db)) return 0;
  return Math.min(1, Math.max(0, (db + 60) / 60));
}

/** 진행 단계 문구 (WORDS.md §3). 키는 코어 이벤트 키라 바꾸지 않는다 */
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
  // 앱 안 상태: 녹음 전사가 파일 가져오기가 끝나길 기다린다 (App.tsx waitDir)
  wait_convert: t("앞선 변환이 끝나면 시작합니다"), // 녹음 화면: 앞선 녹음·파일·변환 전 노트의 변환을 기다린다
  // 실시간 자막 (Phase 7.2, `tractus live`)
  live_load: t("실시간 변환 준비 중…"),
  live: t("실시간 텍스트 변환"),
};

/** 모르는 단계 키의 대체 문구 */
export const STAGE_FALLBACK = t("준비 중…");

/** 입력 중일 때는 단축키를 먹지 않는다: 글 입력, 세그먼트 편집(contentEditable), 재생 위치 막대(range, 방향키를 직접 쓴다). */
export function isTypingTarget(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  return el.isContentEditable || el.closest("[contenteditable]:not([contenteditable=false])") !== null || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName);
}

