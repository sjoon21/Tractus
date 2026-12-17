import { t } from "../i18n";
import { segText, segmentIndexAt, type Segment } from "./transcript";

// Source: bbc/react-transcript-editor defaultHotKeys.js (MIT)
export const RATES = [0.8, 1, 1.2, 1.5, 1.8, 2];
export const SEEK_STEP = 5;
export const SEEK_STEP_BIG = 10;

export function stepRate(rate: number, dir: 1 | -1): number {
  const next = dir > 0 ? RATES.find((r) => r > rate + 1e-9) : [...RATES].reverse().find((r) => r < rate - 1e-9);
  return next ?? (dir > 0 ? Math.max(rate, RATES[RATES.length - 1]) : Math.min(rate, RATES[0]));
}

export const parseRate = (raw: string | null): number => RATES.find((r) => String(r) === raw?.trim()) ?? 1;

export const SILENCE_GAP = 1.0;
export const SILENCE_LEAD = 0.2;

export function silenceSkip(segments: Segment[], t: number): number | null {
  const i = segmentIndexAt(segments, t);
  if (i >= 0 && t < segments[i].end) return null;
  const next = segments[i + 1];
  return next && next.start - t > SILENCE_GAP ? next.start - SILENCE_LEAD : null;
}

export type TextEdit = { id: string; text: string };

export const oneLine = (s: string): string =>
  s
    .replace(/[\s\x1c-\x1f\x85]+/g, " ")
    .trim()
    .replace(/[\x00-\x1f\x7f-\x9f]/g, "");

export function applyEdits(segments: Segment[], edits: TextEdit[]): Segment[] {
  const by = new Map(edits.map((e) => [e.id, oneLine(e.text)]));
  return segments.map((s) => {
    const text = by.get(s.id);
    return text === undefined ? s : { ...s, corrected_text: text === oneLine(s.text) ? null : text };
  });
}

export function inverseEdits(segments: Segment[], edits: TextEdit[]): TextEdit[] {
  const by = new Map(segments.map((s) => [s.id, s]));
  return edits.flatMap((e) => {
    const s = by.get(e.id);
    return s ? [{ id: e.id, text: segText(s) }] : [];
  });
}

// Quirk: WebKit은 compositionend가 keydown보다 먼저 와서 isComposing이 false인 keyCode 229 keydown이 온다.
export const isImeKey = (e: { isComposing?: boolean; keyCode?: number }, composing = false): boolean => composing || !!e.isComposing || e.keyCode === 229;

export interface Match {
  id: string;
  start: number;
  length: number;
}

const literal = (q: string) => new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");

export function findMatches(segments: Segment[], query: string): Match[] {
  if (!query) return [];
  const re = literal(query);
  return segments.flatMap((s) => [...segText(s).matchAll(re)].map((m) => ({ id: s.id, start: m.index, length: m[0].length })));
}

export function replaceEdits(segments: Segment[], query: string, replacement: string, only?: Match): TextEdit[] {
  if (!query) return [];
  return segments.flatMap((s) => {
    if (only && s.id !== only.id) return [];
    const before = segText(s);
    const text = before.replace(literal(query), (m, offset: number) => (!only || offset === only.start ? replacement : m));
    return oneLine(text) !== oneLine(before) && oneLine(text) ? [{ id: s.id, text }] : [];
  });
}

export const IMPORT_EXTS = ["m4a", "mp3", "wav", "aac", "flac", "ogg", "opus", "webm", "mp4", "mov", "m4v"];
export const baseName = (path: string): string => path.split(/[\\/]/).pop() ?? path;
export function isImportable(path: string): boolean {
  const m = /^[^.].*\.([^.]+)$/.exec(baseName(path));
  return !!m && IMPORT_EXTS.includes(m[1].toLowerCase());
}

export const EXPORT_FORMATS: { format: string; ext: string; label: string; note: string }[] = [
  { format: "txt", ext: "txt", label: t("텍스트"), note: t("[시각] 참석자: 대화 내용") },
  { format: "md", ext: "md", label: "Markdown", note: t("대화 내용 + 요약") },
  { format: "srt", ext: "srt", label: t("SRT 자막"), note: t("영상 편집기") },
  { format: "vtt", ext: "vtt", label: t("WebVTT 자막"), note: t("브라우저·Obsidian") },
  { format: "csv", ext: "csv", label: "CSV", note: "Excel" },
  { format: "docx", ext: "docx", label: "Word", note: "Word·Pages" },
  { format: "bundle", ext: "zip", label: t("전체 백업 (ZIP)"), note: t("오디오 원본 + 대화 내용 + 요약") },
];

export function exportFilename(createdAt: string, title: string, ext: string): string {
  const day = /^\d{4}-\d{2}-\d{2}/.exec(createdAt)?.[0] ?? t("노트");
  const clean = title.replace(/[/\\:*?\x22<>|\x00-\x1f]/g, " ").replace(/\s+/g, " ").trim().slice(0, 80);
  const name = clean || t("제목 없음");
  return `${day}_${name}.${ext}`;
}

export interface SummaryLike {
  summary: string;
  topics: { title: string; segment_ids: string[] }[];
  decisions: { text: string; segment_ids: string[] }[];
  action_items: { task: string; owner: string | null; due: string | null; segment_ids: string[] }[];
}

export function summaryMarkdown(s: SummaryLike): string {
  const section = (title: string, lines: string[]) => (lines.length ? [`## ${title}`, "", ...lines, ""] : []);
  return [
    ...section(t("요약"), [s.summary]),
    ...section(t("결정 사항"), s.decisions.map((d) => `- ${d.text}`)),
    ...section(t("할 일"), s.action_items.map((a) => `- [ ] ${a.task}${a.owner || a.due ? ` — ${[a.owner, a.due].filter(Boolean).join(", ")}` : ""}`)),
    ...section(t("주제"), s.topics.map((t) => `- ${t.title}`)),
  ].join("\n");
}

export const REPLAY_BACK_S = 1.5;

export function replayStart(segs: readonly { start: number }[], t: number): number | null {
  let i = -1;
  for (let k = 0; k < segs.length && segs[k].start <= t; k++) i = k;
  if (i < 0) return segs.length ? segs[0].start : null;
  return t - segs[i].start < REPLAY_BACK_S && i > 0 ? segs[i - 1].start : segs[i].start;
}

