import { t } from "./i18n";
import { EXPORT_FORMATS, fmtTime, isMemoLineId, oneLine, parseHms, segText, type NoteMemo, type Segment } from "./lib";

export const TITLE_MAX = 120;
export const TITLE_EMPTY = t("제목을 입력하세요.");
export const TITLE_TOO_LONG = t("제목은 {n}자까지 쓸 수 있습니다.", { n: TITLE_MAX });

export type TitleCheck = { ok: true; title: string } | { ok: false; error: string };

export function checkTitle(raw: string): TitleCheck {
  const title = oneLine(raw);
  if (!title) return { ok: false, error: TITLE_EMPTY };
  if ([...title].length > TITLE_MAX) return { ok: false, error: TITLE_TOO_LONG };
  return { ok: true, title };
}

export type NoteKind = "recording" | "memo";

export const kindOf = (m: { kind?: string | null }): NoteKind => (m.kind === "memo" ? "memo" : "recording");
export const isMemo = (m: { kind?: string | null }): boolean => kindOf(m) === "memo";

export function noteTime(m: { kind?: string | null; duration_sec: number }): string {
  return isMemo(m) ? "" : fmtTime(m.duration_sec);
}

export function exportFormatsFor(memo: boolean, recorded = false): typeof EXPORT_FORMATS {
  if (recorded) return EXPORT_FORMATS.filter((f) => f.format !== "srt" && f.format !== "vtt");
  if (!memo) return EXPORT_FORMATS;
  const note: Record<string, string> = { txt: t("메모 본문"), md: t("메모 + 요약"), bundle: t("메모 내용 + 요약") };
  return EXPORT_FORMATS.filter((f) => f.format !== "srt" && f.format !== "vtt").map((f) => ({ ...f, note: note[f.format] ?? f.note }));
}

export interface LineSpan {
  line: number;
  start: number;
  end: number;
}

export function lineSpans(body: string): LineSpan[] {
  const out: LineSpan[] = [];
  let at = 0;
  body.split("\n").forEach((text, i) => {
    if (text.trim()) out.push({ line: i + 1, start: at, end: at + text.length });
    at += text.length + 1;
  });
  return out;
}

export function segmentSpans(body: string, segments: Segment[]): Map<string, LineSpan> {
  const spans = lineSpans(body);
  const out = new Map<string, LineSpan>();
  segments.forEach((s, i) => {
    const sp = spans[i];
    if (sp && body.slice(sp.start, sp.end).trim() === segText(s).trim()) out.set(s.id, sp);
  });
  return out;
}

export function citedRange(text: string, body: string, segments: Segment[], segId: string): { start: number; end: number } | null {
  const seg = segments.find((s) => s.id === segId);
  const sp = segmentSpans(body, segments).get(segId);
  if (sp && text === body) return sp;
  const want = seg && segText(seg).trim();
  if (!want) return null;
  const at = text.indexOf(want);
  return at < 0 ? null : { start: at, end: at + want.length };
}

export const memoLineSegments = (memo: NoteMemo | null | undefined): Segment[] =>
  (memo?.lines ?? []).map((l) => ({ id: l.id, start: 0, end: 0, text: l.text, line: l.line }));

export const memoLineNumbers = (memo: NoteMemo | null | undefined): Map<string, number> => new Map((memo?.lines ?? []).map((l) => [l.id, l.line]));

export type EditKind = "text" | "memo";

export function staleSentence(kinds: EditKind[]): string {
  const text = kinds.includes("text");
  const memo = kinds.includes("memo");
  return text && memo ? t("대화 내용과 메모를 수정했습니다") : memo ? t("메모를 수정했습니다") : t("대화 내용을 수정했습니다");
}

export interface HitSegment {
  id: string;
  time: string;
  text: string;
  source?: string;
  line?: number;
}

export interface HitView {
  memo: boolean;
  tagged: boolean;
  label: string;
  seek: { segId: string; t: number };
}

export function hitView(s: HitSegment, memoNote: boolean): HitView {
  const tagged = s.source === "memo" || isMemoLineId(s.id);
  const memo = memoNote || tagged;
  if (!memo) return { memo, tagged, label: fmtTime(parseHms(s.time)), seek: { segId: s.id, t: parseHms(s.time) } };
  const line = s.line ?? /^(?:메모 )?(\d+)번째 줄$/.exec(s.time)?.[1]; // i18n-ok: 코어가 내는 위치 표기
  return { memo, tagged, label: line ? t("{n}번째 줄", { n: line }) : t("메모"), seek: { segId: s.id, t: 0 } };
}

export const AUTOSAVE_MS = 1200;

export type SaveStatus = "saved" | "dirty" | "saving" | "failed";
export interface SaveState {
  status: SaveStatus;
  error?: unknown;
}

export interface AutosaveDeps {
  save: (body: string) => Promise<void>;
  initial: string;
  onState: (s: SaveState) => void;
  setTimer: (fn: () => void, ms: number) => unknown;
  clearTimer: (h: unknown) => void;
  debounceMs?: number;
}

export interface Autosave {
  change: (body: string) => void;
  flush: () => Promise<boolean>;
  isDirty: () => boolean;
  dispose: () => void;
}

export function createAutosave(deps: AutosaveDeps): Autosave {
  const wait = deps.debounceMs ?? AUTOSAVE_MS;
  let latest = deps.initial;
  let saved = deps.initial;
  let timer: unknown = null;
  let inflight: Promise<void> | null = null;
  let failed: { error: unknown } | null = null;
  let disposed = false;

  const state = (): SaveState => (inflight ? { status: "saving" } : failed ? { status: "failed", error: failed.error } : { status: latest !== saved ? "dirty" : "saved" });
  const emit = () => !disposed && deps.onState(state());
  const disarm = () => {
    if (timer !== null) deps.clearTimer(timer);
    timer = null;
  };
  const arm = () => {
    disarm();
    timer = deps.setTimer(() => {
      timer = null;
      void saveOnce();
    }, wait);
  };

  function saveOnce(): Promise<void> {
    if (inflight) return inflight;
    if (disposed || latest === saved) return Promise.resolve();
    const body = latest;
    failed = null;
    inflight = deps
      .save(body)
      .then(
        () => void (saved = body),
        (error) => void (failed = { error }),
      )
      .then(() => {
        inflight = null;
        if (latest === saved) failed = null;
        emit();
        if (!failed && latest !== saved && !disposed) arm();
      });
    emit();
    return inflight;
  }

  return {
    change(body) {
      if (disposed) return;
      latest = body;
      if (latest === saved) failed = null;
      if (inflight) return;
      emit();
      if (latest === saved) disarm();
      else arm();
    },
    async flush() {
      disarm();
      for (;;) {
        await saveOnce();
        if (failed || latest === saved || disposed) return latest === saved;
        disarm();
      }
    },
    isDirty: () => latest !== saved,
    dispose() {
      disposed = true;
      disarm();
    },
  };
}

interface Open {
  flush: () => Promise<boolean>;
  drop: () => void;
}
const open = new Map<string, Open>();

export function registerMemo(id: string, h: Open): () => void {
  open.set(id, h);
  return () => void (open.get(id) === h && open.delete(id));
}

export async function flushMemos(): Promise<boolean> {
  const results = await Promise.all([...open.values()].map((h) => h.flush()));
  return results.every(Boolean);
}

export async function settleMemo(id: string): Promise<void> {
  await open.get(id)?.flush();
}

export function dropMemo(id: string): void {
  open.get(id)?.drop();
}

export const SAVE_FAILED = t("저장하지 못했습니다");
export const SAVE_STATUS: Record<SaveStatus, string> = { saved: t("저장됨"), dirty: "", saving: t("저장 중…"), failed: SAVE_FAILED };
